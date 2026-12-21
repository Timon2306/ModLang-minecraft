use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportCacheResult {
    pub files_count: usize,
    pub imported_total: usize,
    pub added: usize,
    pub updated: usize,
    pub skipped_empty: usize,
    pub total_after: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheInfo {
    pub count: usize,
    pub file_path: String,
    pub file_size_mb: f64,
}

#[derive(Clone)]
pub struct TranslationCache {
    filepath: PathBuf,
    data: Arc<RwLock<HashMap<String, String>>>,
    save_lock: Arc<Mutex<()>>,
    dirty: Arc<AtomicBool>,
    changes_count: Arc<AtomicUsize>,
}

impl TranslationCache {
    pub fn new<P: AsRef<Path>>(filepath: P, _dictionary: &HashMap<String, String>) -> (Self, usize) {
        let path = filepath.as_ref().to_path_buf();
        let data_map = load_map_with_backup(&path);

        let cache = Self {
            filepath: path,
            data: Arc::new(RwLock::new(data_map)),
            save_lock: Arc::new(Mutex::new(())),
            dirty: Arc::new(AtomicBool::new(false)),
            changes_count: Arc::new(AtomicUsize::new(0)),
        };

        (cache, 0)
    }

    /// Safely merges a legacy cache file (e.g. from CWD) into the persistent app_data_dir cache
    /// without deleting or modifying the legacy file.
    pub fn migrate_from_legacy<P: AsRef<Path>>(&self, legacy_path: P) -> usize {
        let src = legacy_path.as_ref();
        if !src.exists() || src == self.filepath.as_path() {
            return 0;
        }
        let Ok(file) = File::open(src) else {
            return 0;
        };
        let reader = BufReader::with_capacity(256 * 1024, file);
        let Ok(legacy_map) = serde_json::from_reader::<_, HashMap<String, String>>(reader) else {
            return 0;
        };
        if legacy_map.is_empty() {
            return 0;
        }

        let mut added = 0usize;
        {
            let mut writer = self.data.write();
            for (k, v) in legacy_map {
                if v.trim().is_empty() {
                    continue;
                }
                if !writer.contains_key(&k) {
                    writer.insert(k, v);
                    added += 1;
                }
            }
        }

        if added > 0 {
            self.dirty.store(true, Ordering::SeqCst);
            let _ = self.save_checked();
        }
        added
    }

    pub fn filepath(&self) -> &Path {
        &self.filepath
    }

    pub fn get_info(&self) -> CacheInfo {
        let count = self.len();
        let bytes = fs::metadata(&self.filepath).map(|m| m.len()).unwrap_or(0);
        CacheInfo {
            count,
            file_path: self.filepath.to_string_lossy().to_string(),
            file_size_mb: (bytes as f64 / (1024.0 * 1024.0) * 100.0).round() / 100.0,
        }
    }

    pub fn make_key(api_code: &str, source_text: &str) -> String {
        format!("{}_{}", api_code, source_text)
    }

    pub fn get(&self, api_code: &str, source_text: &str) -> Option<String> {
        let key = Self::make_key(api_code, source_text);
        self.data.read().get(&key).cloned()
    }

    pub fn set(&self, api_code: &str, source_text: &str, translated: &str) {
        if translated.trim().is_empty() {
            return;
        }
        let key = Self::make_key(api_code, source_text);
        {
            let mut writer = self.data.write();
            writer.insert(key, translated.to_string());
        }
        self.dirty.store(true, Ordering::SeqCst);
        let changes = self.changes_count.fetch_add(1, Ordering::SeqCst) + 1;
        if changes % 200 == 0 {
            self.save();
        }
    }

    pub fn len(&self) -> usize {
        self.data.read().len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.read().is_empty()
    }

    pub fn clear(&self) {
        {
            let mut writer = self.data.write();
            writer.clear();
        }
        self.dirty.store(true, Ordering::SeqCst);
        let _ = self.save_checked();
    }

    pub fn save(&self) {
        let _ = self.save_checked();
    }

    pub fn save_checked(&self) -> Result<(), String> {
        let _guard = self.save_lock.lock();
        if !self.dirty.swap(false, Ordering::SeqCst) {
            return Ok(());
        }

        if let Some(parent) = self.filepath.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                self.dirty.store(true, Ordering::SeqCst);
                return Err(format!("Не удалось создать папку кэша: {}", e));
            }
        }

        let tmp_path = self.filepath.with_extension("json.tmp");
        let bak_path = self.filepath.with_extension("json.bak");

        let write_result = (|| -> Result<(), String> {
            let file = File::create(&tmp_path).map_err(|e| e.to_string())?;
            let mut writer = BufWriter::with_capacity(256 * 1024, file);
            {
                let reader = self.data.read();
                serde_json::to_writer(&mut writer, &*reader).map_err(|e| e.to_string())?;
            }
            writer.flush().map_err(|e| e.to_string())?;
            let inner = writer.into_inner().map_err(|e| e.to_string())?;
            inner.sync_all().map_err(|e| e.to_string())?;
            Ok(())
        })();

        if let Err(err) = write_result {
            let _ = fs::remove_file(&tmp_path);
            self.dirty.store(true, Ordering::SeqCst);
            return Err(format!("Ошибка записи кэша: {}", err));
        }

        // Keep a backup of the previous non-empty cache before swapping
        if self.filepath.exists() {
            if let Ok(meta) = fs::metadata(&self.filepath) {
                if meta.len() > 2 {
                    let _ = fs::copy(&self.filepath, &bak_path);
                }
            }
        }

        // Atomic replace (on Windows remove target first if rename refuses to overwrite)
        if let Err(_first_err) = fs::rename(&tmp_path, &self.filepath) {
            if self.filepath.exists() {
                let _ = fs::remove_file(&self.filepath);
            }
            if let Err(e) = fs::rename(&tmp_path, &self.filepath) {
                // Restore backup if needed
                if !self.filepath.exists() && bak_path.exists() {
                    let _ = fs::copy(&bak_path, &self.filepath);
                }
                let _ = fs::remove_file(&tmp_path);
                self.dirty.store(true, Ordering::SeqCst);
                return Err(format!("Ошибка сохранения кэша: {}", e));
            }
        }

        Ok(())
    }

    pub fn export_to_json<P: AsRef<Path>>(&self, path: P) -> Result<(), String> {
        let dest = path.as_ref();
        if let Some(parent) = dest.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let tmp = dest.with_extension("json.tmp");
        let file = File::create(&tmp).map_err(|e| e.to_string())?;
        let mut writer = BufWriter::with_capacity(256 * 1024, file);
        {
            let reader = self.data.read();
            serde_json::to_writer_pretty(&mut writer, &*reader).map_err(|e| e.to_string())?;
        }
        writer.flush().map_err(|e| e.to_string())?;
        drop(writer);
        if let Err(_) = fs::rename(&tmp, dest) {
            if dest.exists() {
                let _ = fs::remove_file(dest);
            }
            fs::rename(&tmp, dest).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Merges one or more JSON cache files into ModLang's persistent internal cache.
    /// Existing entries are preserved (never wiped); empty values are skipped.
    /// After import, the original source files can safely be deleted.
    pub fn import_from_json_files(&self, paths: &[String]) -> Result<ImportCacheResult, String> {
        let mut imported_total = 0usize;
        let mut added = 0usize;
        let mut updated = 0usize;
        let mut skipped_empty = 0usize;
        let mut files_count = 0usize;

        for p in paths {
            let path = Path::new(p);
            let file = File::open(path)
                .map_err(|e| format!("Не удалось открыть «{}»: {}", path.display(), e))?;
            let reader = BufReader::with_capacity(256 * 1024, file);
            let imported: HashMap<String, String> = serde_json::from_reader(reader)
                .map_err(|e| format!("Некорректный JSON в «{}»: {}", path.display(), e))?;

            files_count += 1;
            imported_total += imported.len();

            let mut writer = self.data.write();
            for (k, v) in imported {
                if v.trim().is_empty() {
                    skipped_empty += 1;
                    continue;
                }
                match writer.get(&k) {
                    None => {
                        writer.insert(k, v);
                        added += 1;
                    }
                    Some(existing) if existing.trim().is_empty() => {
                        writer.insert(k, v);
                        updated += 1;
                    }
                    Some(existing) if existing != &v => {
                        // Prefer keeping already-stored non-empty translation when merging
                        // so importing an older/weaker pack never overwrites newer good entries
                        // (unless the existing value is literally identical to source text).
                        let source_part = k.split_once('_').map(|(_, s)| s).unwrap_or("");
                        if existing.trim() == source_part.trim() && v.trim() != source_part.trim() {
                            writer.insert(k, v);
                            updated += 1;
                        }
                    }
                    Some(_) => {}
                }
            }
        }

        let total_after = self.len();
        if added > 0 || updated > 0 {
            self.dirty.store(true, Ordering::SeqCst);
            self.save_checked()?;
        }

        Ok(ImportCacheResult {
            files_count,
            imported_total,
            added,
            updated,
            skipped_empty,
            total_after,
        })
    }

    pub fn import_from_json<P: AsRef<Path>>(&self, path: P) -> Result<usize, String> {
        let p = path.as_ref().to_string_lossy().to_string();
        let res = self.import_from_json_files(&[p])?;
        Ok(res.added + res.updated)
    }
}

fn load_map_with_backup(path: &Path) -> HashMap<String, String> {
    if path.exists() {
        if let Ok(file) = File::open(path) {
            let reader = BufReader::with_capacity(256 * 1024, file);
            if let Ok(raw_map) = serde_json::from_reader::<_, HashMap<String, String>>(reader) {
                return raw_map;
            }
        }
    }
    // Recover from automatic backup if main file is missing or corrupted
    let bak = path.with_extension("json.bak");
    if bak.exists() {
        if let Ok(file) = File::open(&bak) {
            let reader = BufReader::with_capacity(256 * 1024, file);
            if let Ok(raw_map) = serde_json::from_reader::<_, HashMap<String, String>>(reader) {
                return raw_map;
            }
        }
    }
    HashMap::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cache_merge_persists_after_source_deletion() {
        let dir = std::env::temp_dir().join(format!("modlang_cache_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let store_path = dir.join("cache.json");
        let file1 = dir.join("import1.json");
        let file2 = dir.join("import2.json");

        fs::write(
            &file1,
            r#"{"ru_Iron Ingot":"Железный слиток","ru_Empty":"","ru_Stone":"Stone"}"#,
        )
        .unwrap();
        fs::write(
            &file2,
            r#"{"ru_Gold Ingot":"Золотой слиток","ru_Stone":"Камень","ru_Iron Ingot":"Старый перевод"}"#,
        )
        .unwrap();

        let (cache, _) = TranslationCache::new(&store_path, &HashMap::new());
        let res = cache
            .import_from_json_files(&[
                file1.to_string_lossy().to_string(),
                file2.to_string_lossy().to_string(),
            ])
            .unwrap();

        assert_eq!(res.files_count, 2);
        assert_eq!(res.skipped_empty, 1);
        assert_eq!(res.total_after, 3);

        // Delete original imported files
        fs::remove_file(&file1).unwrap();
        fs::remove_file(&file2).unwrap();

        // Reload from persistent cache.json
        let (reloaded, _) = TranslationCache::new(&store_path, &HashMap::new());
        assert_eq!(reloaded.len(), 3);
        assert_eq!(
            reloaded.get("ru", "Iron Ingot").as_deref(),
            Some("Железный слиток")
        );
        assert_eq!(
            reloaded.get("ru", "Gold Ingot").as_deref(),
            Some("Золотой слиток")
        );
        // Existing untranslated value upgraded from second file
        assert_eq!(reloaded.get("ru", "Stone").as_deref(), Some("Камень"));

        let _ = fs::remove_dir_all(&dir);
    }
}
