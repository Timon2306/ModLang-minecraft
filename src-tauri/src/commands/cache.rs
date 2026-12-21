use std::sync::Arc;
use tauri::State;

use crate::core::cache::{CacheInfo, ImportCacheResult};
use crate::state::job_runner::AppState;

#[tauri::command]
pub fn get_cache_stats_cmd(state: State<'_, Arc<AppState>>) -> usize {
    state.cache.len()
}

#[tauri::command]
pub fn get_cache_info_cmd(state: State<'_, Arc<AppState>>) -> CacheInfo {
    state.cache.get_info()
}

#[tauri::command]
pub fn clear_cache_cmd(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state.cache.clear();
    Ok(())
}

#[tauri::command]
pub fn export_cache_cmd(
    export_path: String,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    state.cache.export_to_json(export_path)
}

#[tauri::command]
pub fn import_cache_cmd(
    import_path: Option<String>,
    import_paths: Option<Vec<String>>,
    state: State<'_, Arc<AppState>>,
) -> Result<ImportCacheResult, String> {
    let mut paths = import_paths.unwrap_or_default();
    if let Some(single) = import_path {
        if !single.trim().is_empty() && !paths.contains(&single) {
            paths.push(single);
        }
    }
    if paths.is_empty() {
        return Err("Не выбраны файлы кэша для импорта".to_string());
    }
    state.cache.import_from_json_files(&paths)
}

#[tauri::command]
pub fn open_cache_folder_cmd(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let folder = state
        .cache
        .filepath()
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let _ = std::fs::create_dir_all(&folder);
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer").arg(&folder).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(&folder).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(&folder).spawn();
    }
    Ok(())
}
