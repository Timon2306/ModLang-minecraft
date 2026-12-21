use std::fs::{self, File};
use std::io::{self, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use parking_lot::{Mutex, RwLock};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};
use tokio_util::sync::CancellationToken;
use zip::ZipArchive;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareInfo {
    pub cpu_name: String,
    pub cpu_cores: usize,
    pub cpu_threads: usize,
    pub ram_total_gb: f64,
    pub ram_free_gb: f64,
    pub gpu_name: String,
    pub vram_gb: f64,
    pub recommended_backend: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalModelPreset {
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub description: String,
    pub architecture: String, // "MT" | "MoE" | "Dense"
    pub is_moe: bool,
    pub active_params: String,
    pub total_params: String,
    pub quant: String,
    pub prompt_style: String, // "hy_mt" | "translategemma" | "json_batch"
    pub filename: String,
    pub download_url: String,
    pub size_bytes: u64,
    pub size_gb: f64,
    pub min_vram_gb: f64,
    pub min_ram_gb: f64,
    pub badge: String,
    pub speed_hint: String,
    pub quality_hint: String,
    pub is_recommended: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalModelStatus {
    pub preset: LocalModelPreset,
    pub downloaded: bool,
    pub file_path: String,
    pub partial_bytes: u64,
    pub fit_status: String, // "ideal" | "tight" | "too_big"
    pub fit_reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalServerStatus {
    pub running: bool,
    pub port: u16,
    pub url: String,
    pub model_id: String,
    pub model_name: String,
    pub backend: String,
    pub parallel: usize,
    pub prompt_style: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalDownloadProgress {
    pub target_id: String, // "runtime:vulkan" | "runtime:cpu" | preset_id
    pub label: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: f64,
    pub speed_mb_s: f64,
    pub eta: String,
    pub status: String, // "downloading" | "extracting" | "done" | "cancelled" | "error"
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalLlmOverview {
    pub hardware: HardwareInfo,
    pub models_dir: String,
    pub runtime_dir: String,
    pub total_models_size_bytes: u64,
    pub vulkan_installed: bool,
    pub cpu_installed: bool,
    pub active_backend: String,
    pub server: LocalServerStatus,
    pub models: Vec<LocalModelStatus>,
    pub is_downloading: bool,
    pub downloading_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeedTestSample {
    pub source: String,
    pub translated: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeedTestResult {
    pub model_name: String,
    pub backend: String,
    pub elapsed_ms: u64,
    pub strings_count: usize,
    pub strings_per_sec: f64,
    pub tokens_per_sec: f64,
    pub samples: Vec<SpeedTestSample>,
}

struct RunningServer {
    child: Child,
    port: u16,
    model_id: String,
    model_name: String,
    backend: String,
    parallel: usize,
    prompt_style: String,
}

pub struct LocalLlmManager {
    base_dir: PathBuf,
    hardware: HardwareInfo,
    server: Mutex<Option<RunningServer>>,
    download_cancel: RwLock<Option<CancellationToken>>,
    downloading_id: RwLock<Option<String>>,
    http: Client,
}

impl LocalLlmManager {
    pub fn new(base_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(base_dir.join("models"));
        let _ = fs::create_dir_all(base_dir.join("runtime"));
        let hardware = detect_hardware();
        let http = Client::builder()
            .user_agent("ModLang-Minecraft-Translator/1.1")
            .connect_timeout(Duration::from_secs(20))
            .build()
            .unwrap_or_default();

        Self {
            base_dir,
            hardware,
            server: Mutex::new(None),
            download_cancel: RwLock::new(None),
            downloading_id: RwLock::new(None),
            http,
        }
    }

    pub fn resolve_base_dir(app_handle: &AppHandle) -> PathBuf {
        if let Ok(dir) = app_handle.path().app_data_dir() {
            return dir.join("local_llm");
        }
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("local_llm")))
            .unwrap_or_else(|| PathBuf::from("local_llm"))
    }

    pub fn models_dir(&self) -> PathBuf {
        self.base_dir.join("models")
    }

    pub fn runtime_dir(&self, backend: &str) -> PathBuf {
        self.base_dir.join("runtime").join(backend)
    }

    pub fn server_binary_path(&self, backend: &str) -> PathBuf {
        let exe_name = if cfg!(target_os = "windows") {
            "llama-server.exe"
        } else {
            "llama-server"
        };
        let direct = self.runtime_dir(backend).join(exe_name);
        if direct.exists() {
            return direct;
        }
        // Fallback: search one/two levels inside runtime/<backend>
        for entry in walkdir::WalkDir::new(self.runtime_dir(backend))
            .max_depth(3)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            if entry.file_type().is_file()
                && entry
                    .file_name()
                    .to_string_lossy()
                    .eq_ignore_ascii_case(exe_name)
            {
                return entry.path().to_path_buf();
            }
        }
        direct
    }

    pub fn is_runtime_installed(&self, backend: &str) -> bool {
        self.server_binary_path(backend).exists()
    }

    pub fn resolve_backend(&self, requested: &str) -> String {
        let req = requested.trim().to_lowercase();
        if req == "cpu" {
            return "cpu".to_string();
        }
        if req == "vulkan" {
            return "vulkan".to_string();
        }
        // auto
        if self.is_runtime_installed("vulkan") {
            "vulkan".to_string()
        } else if self.hardware.recommended_backend == "vulkan" && !self.is_runtime_installed("cpu") {
            "vulkan".to_string()
        } else if self.is_runtime_installed("cpu") {
            "cpu".to_string()
        } else {
            self.hardware.recommended_backend.clone()
        }
    }

    pub fn presets() -> Vec<LocalModelPreset> {
        vec![
            LocalModelPreset {
                id: "hy-mt-1.5-7b".to_string(),
                name: "HY-MT1.5 7B".to_string(),
                subtitle: "Специализированный переводчик · Q4_K_M".to_string(),
                description: "Узкоспециализированный переводчик. Точно переводит русский и игровые формулировки, подходит для карт от 6 ГБ VRAM.".to_string(),
                architecture: "MT".to_string(),
                is_moe: false,
                active_params: "7B".to_string(),
                total_params: "7B".to_string(),
                quant: "Q4_K_M".to_string(),
                prompt_style: "hy_mt".to_string(),
                filename: "HY-MT1.5-7B-Q4_K_M.gguf".to_string(),
                download_url: "https://huggingface.co/tencent/HY-MT1.5-7B-GGUF/resolve/main/HY-MT1.5-7B-Q4_K_M.gguf".to_string(),
                size_bytes: 4_624_649_312,
                size_gb: 4.31,
                min_vram_gb: 5.5,
                min_ram_gb: 8.0,
                badge: "ТОП КАЧЕСТВО".to_string(),
                speed_hint: "Средняя скорость".to_string(),
                quality_hint: "Отличный русский перевод".to_string(),
                is_recommended: false,
            },
            LocalModelPreset {
                id: "lfm2.5-8b-a1b".to_string(),
                name: "LFM2.5 8B-A1B".to_string(),
                subtitle: "MoE (~1B активных) · Q4_K_M".to_string(),
                description: "MoE («связь экспертов»): на каждый токен активно ~1B параметров. Очень быстрая генерация пачками с поддержкой русского языка.".to_string(),
                architecture: "MoE".to_string(),
                is_moe: true,
                active_params: "1B".to_string(),
                total_params: "8B".to_string(),
                quant: "Q4_K_M".to_string(),
                prompt_style: "json_batch".to_string(),
                filename: "LFM2.5-8B-A1B-Q4_K_M.gguf".to_string(),
                download_url: "https://huggingface.co/LiquidAI/LFM2.5-8B-A1B-GGUF/resolve/main/LFM2.5-8B-A1B-Q4_K_M.gguf".to_string(),
                size_bytes: 5_155_564_768,
                size_gb: 4.80,
                min_vram_gb: 6.0,
                min_ram_gb: 8.0,
                badge: "MoE · СКОРОСТЬ".to_string(),
                speed_hint: "Высокая скорость (MoE)".to_string(),
                quality_hint: "Хороший + контекст батчами".to_string(),
                is_recommended: false,
            },
            LocalModelPreset {
                id: "translategemma-4b".to_string(),
                name: "TranslateGemma 4B".to_string(),
                subtitle: "Специализированный переводчик · Q4_K_M".to_string(),
                description: "Переводческая модель Google на базе Gemma (55 языков, включая русский). Лёгкая, отлично влезает в VRAM с запасом под параллельные потоки.".to_string(),
                architecture: "MT".to_string(),
                is_moe: false,
                active_params: "4B".to_string(),
                total_params: "4B".to_string(),
                quant: "Q4_K_M".to_string(),
                prompt_style: "translategemma".to_string(),
                filename: "translategemma-4b-it.Q4_K_M.gguf".to_string(),
                download_url: "https://huggingface.co/mradermacher/translategemma-4b-it-GGUF/resolve/main/translategemma-4b-it.Q4_K_M.gguf".to_string(),
                size_bytes: 2_489_909_760,
                size_gb: 2.32,
                min_vram_gb: 3.5,
                min_ram_gb: 6.0,
                badge: "БАЛАНС".to_string(),
                speed_hint: "Быстрая".to_string(),
                quality_hint: "Очень чистый перевод".to_string(),
                is_recommended: false,
            },
            LocalModelPreset {
                id: "hy-mt-1.5-1.8b".to_string(),
                name: "HY-MT1.5 1.8B".to_string(),
                subtitle: "Ультралёгкий переводчик · Q4_K_M".to_string(),
                description: "Максимальная скорость для гигантских сборок на 50 000+ строк. Работает быстро даже на CPU или слабых видеокартах.".to_string(),
                architecture: "MT".to_string(),
                is_moe: false,
                active_params: "1.8B".to_string(),
                total_params: "1.8B".to_string(),
                quant: "Q4_K_M".to_string(),
                prompt_style: "hy_mt".to_string(),
                filename: "HY-MT1.5-1.8B-Q4_K_M.gguf".to_string(),
                download_url: "https://huggingface.co/tencent/HY-MT1.5-1.8B-GGUF/resolve/main/HY-MT1.5-1.8B-Q4_K_M.gguf".to_string(),
                size_bytes: 1_133_080_512,
                size_gb: 1.06,
                min_vram_gb: 2.0,
                min_ram_gb: 4.0,
                badge: "УЛЬТРА-БЫСТРАЯ".to_string(),
                speed_hint: "Максимальная скорость".to_string(),
                quality_hint: "Лучше Google, для названий".to_string(),
                is_recommended: false,
            },
            LocalModelPreset {
                id: "qwen3-4b-instruct".to_string(),
                name: "Qwen3 4B Instruct".to_string(),
                subtitle: "Контекстная LLM (без <think>) · Q4_K_M".to_string(),
                description: "Универсальная модель без долгих рассуждений. Хорошо держит JSON-формат и игровой контекст квестов/описаний.".to_string(),
                architecture: "Dense".to_string(),
                is_moe: false,
                active_params: "4B".to_string(),
                total_params: "4B".to_string(),
                quant: "Q4_K_M".to_string(),
                prompt_style: "json_batch".to_string(),
                filename: "Qwen3-4B-Instruct-2507-Q4_K_M.gguf".to_string(),
                download_url: "https://huggingface.co/unsloth/Qwen3-4B-Instruct-2507-GGUF/resolve/main/Qwen3-4B-Instruct-2507-Q4_K_M.gguf".to_string(),
                size_bytes: 2_497_281_120,
                size_gb: 2.33,
                min_vram_gb: 3.5,
                min_ram_gb: 6.0,
                badge: "ЛОР + JSON".to_string(),
                speed_hint: "Быстрая".to_string(),
                quality_hint: "Хорош для квестов и книг".to_string(),
                is_recommended: false,
            },
            LocalModelPreset {
                id: "qwen3-30b-a3b".to_string(),
                name: "Qwen3 30B-A3B Instruct".to_string(),
                subtitle: "Тяжёлый MoE (~3B активных) · Q4_K_M".to_string(),
                description: "Флагманская локальная MoE-модель. Требует 24+ ГБ VRAM или 32+ ГБ RAM.".to_string(),
                architecture: "MoE".to_string(),
                is_moe: true,
                active_params: "3B".to_string(),
                total_params: "30B".to_string(),
                quant: "Q4_K_M".to_string(),
                prompt_style: "json_batch".to_string(),
                filename: "Qwen3-30B-A3B-Instruct-2507-Q4_K_M.gguf".to_string(),
                download_url: "https://huggingface.co/unsloth/Qwen3-30B-A3B-Instruct-2507-GGUF/resolve/main/Qwen3-30B-A3B-Instruct-2507-Q4_K_M.gguf".to_string(),
                size_bytes: 18_556_686_752,
                size_gb: 17.28,
                min_vram_gb: 20.0,
                min_ram_gb: 28.0,
                badge: "ДЛЯ МОЩНЫХ ПК".to_string(),
                speed_hint: "Нужно 24+ ГБ VRAM / 32+ ГБ RAM".to_string(),
                quality_hint: "Топовое качество перевода".to_string(),
                is_recommended: false,
            },
        ]
    }

    pub fn find_preset(preset_id: &str) -> Option<LocalModelPreset> {
        Self::presets().into_iter().find(|p| p.id == preset_id)
    }

    pub fn model_path_for_preset(&self, preset: &LocalModelPreset) -> PathBuf {
        self.models_dir().join(&preset.filename)
    }

    pub fn resolve_model_info(&self, model_id: &str, custom_path: &str) -> Result<(String, String, PathBuf, String, bool), String> {
        if model_id == "custom" || (!custom_path.trim().is_empty() && model_id.is_empty()) {
            let p = PathBuf::from(custom_path.trim());
            if !p.exists() {
                return Err(format!("Файл модели не найден: {}", p.display()));
            }
            let name = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Custom GGUF")
                .to_string();
            let lower = name.to_lowercase();
            let style = if lower.contains("hy-mt") || lower.contains("hymt") {
                "hy_mt"
            } else if lower.contains("translategemma") {
                "translategemma"
            } else {
                "json_batch"
            };
            let is_moe = lower.contains("-a1b") || lower.contains("-a2b") || lower.contains("-a3b") || lower.contains("-a4b") || lower.contains("moe");
            return Ok(("custom".to_string(), name, p, style.to_string(), is_moe));
        }

        let preset = Self::find_preset(model_id)
            .ok_or_else(|| format!("Неизвестная модель: {}", model_id))?;
        let path = self.model_path_for_preset(&preset);
        if !path.exists() {
            return Err(format!(
                "Модель «{}» ещё не скачана. Откройте вкладку «ЛОКАЛЬНЫЙ ИИ» и нажмите «Скачать».",
                preset.name
            ));
        }
        Ok((preset.id, preset.name, path, preset.prompt_style, preset.is_moe))
    }

    fn evaluate_fit(&self, preset: &LocalModelPreset) -> (String, String) {
        let vram = self.hardware.vram_gb;
        let ram = self.hardware.ram_total_gb;

        if vram >= preset.min_vram_gb {
            (
                "ideal".to_string(),
                format!("Целиком в VRAM ({:.1} / {:.0} ГБ)", preset.size_gb, vram),
            )
        } else if vram >= preset.size_gb * 0.7 && ram >= preset.min_ram_gb {
            (
                "tight".to_string(),
                format!("Частично в RAM ({:.1} ГБ модель, {:.1} ГБ VRAM)", preset.size_gb, vram),
            )
        } else if vram < 1.0 && ram >= preset.min_ram_gb + 2.0 {
            (
                "tight".to_string(),
                format!("Запуск на CPU ({:.0} ГБ RAM)", ram),
            )
        } else {
            (
                "too_big".to_string(),
                format!("Нужно {:.0}+ ГБ VRAM или {:.0}+ ГБ RAM", preset.min_vram_gb, preset.min_ram_gb),
            )
        }
    }

    fn recommended_model_id(&self) -> &'static str {
        let vram = self.hardware.vram_gb;
        let ram = self.hardware.ram_total_gb;
        if vram >= 20.0 || ram >= 30.0 {
            "qwen3-30b-a3b"
        } else if vram >= 5.5 {
            "hy-mt-1.5-7b"
        } else if vram >= 3.5 {
            "translategemma-4b"
        } else {
            "hy-mt-1.5-1.8b"
        }
    }

    pub fn get_overview(&self, requested_backend: &str) -> LocalLlmOverview {
        let active_backend = self.resolve_backend(requested_backend);
        let rec_id = self.recommended_model_id();
        let models = Self::presets()
            .into_iter()
            .map(|mut preset| {
                preset.is_recommended = preset.id == rec_id;
                let path = self.model_path_for_preset(&preset);
                let partial = self.models_dir().join(format!("{}.part", preset.filename));
                let downloaded = path.exists();
                let partial_bytes = if !downloaded && partial.exists() {
                    fs::metadata(&partial).map(|m| m.len()).unwrap_or(0)
                } else {
                    0
                };
                let (fit_status, fit_reason) = self.evaluate_fit(&preset);
                LocalModelStatus {
                    preset,
                    downloaded,
                    file_path: path.to_string_lossy().to_string(),
                    partial_bytes,
                    fit_status,
                    fit_reason,
                }
            })
            .collect();

        let downloading_id = self.downloading_id.read().clone().unwrap_or_default();

        let models_dir = self.models_dir();
        let total_models_size_bytes: u64 = fs::read_dir(&models_dir)
            .ok()
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok())
            .filter_map(|e| e.metadata().ok())
            .filter(|m| m.is_file())
            .map(|m| m.len())
            .sum();

        LocalLlmOverview {
            hardware: self.hardware.clone(),
            models_dir: models_dir.to_string_lossy().to_string(),
            runtime_dir: self.base_dir.join("runtime").to_string_lossy().to_string(),
            total_models_size_bytes,
            vulkan_installed: self.is_runtime_installed("vulkan"),
            cpu_installed: self.is_runtime_installed("cpu"),
            active_backend,
            server: self.get_server_status(),
            models,
            is_downloading: !downloading_id.is_empty(),
            downloading_id,
        }
    }

    pub fn get_server_status(&self) -> LocalServerStatus {
        let mut guard = self.server.lock();
        if let Some(srv) = guard.as_mut() {
            match srv.child.try_wait() {
                Ok(None) => {
                    return LocalServerStatus {
                        running: true,
                        port: srv.port,
                        url: format!("http://127.0.0.1:{}/v1/chat/completions", srv.port),
                        model_id: srv.model_id.clone(),
                        model_name: srv.model_name.clone(),
                        backend: srv.backend.clone(),
                        parallel: srv.parallel,
                        prompt_style: srv.prompt_style.clone(),
                    };
                }
                _ => {
                    *guard = None;
                }
            }
        }
        LocalServerStatus {
            running: false,
            port: 0,
            url: String::new(),
            model_id: String::new(),
            model_name: String::new(),
            backend: String::new(),
            parallel: 0,
            prompt_style: String::new(),
        }
    }

    pub fn cancel_download(&self) {
        if let Some(tok) = self.download_cancel.read().as_ref() {
            tok.cancel();
        }
    }

    pub fn delete_model(&self, preset_id: &str) -> Result<(), String> {
        let preset = Self::find_preset(preset_id)
            .ok_or_else(|| format!("Модель не найдена: {}", preset_id))?;
        let status = self.get_server_status();
        if status.running && status.model_id == preset_id {
            self.stop_server();
        }
        let path = self.model_path_for_preset(&preset);
        let partial = self.models_dir().join(format!("{}.part", preset.filename));
        if path.exists() {
            fs::remove_file(&path).map_err(|e| e.to_string())?;
        }
        if partial.exists() {
            let _ = fs::remove_file(&partial);
        }
        Ok(())
    }

    pub fn delete_runtime(&self, backend: &str) -> Result<(), String> {
        let norm = if backend.eq_ignore_ascii_case("cpu") {
            "cpu"
        } else {
            "vulkan"
        };
        let status = self.get_server_status();
        if status.running && status.backend.eq_ignore_ascii_case(norm) {
            self.stop_server();
        }
        let dir = self.runtime_dir(norm);
        if dir.exists() {
            fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub async fn download_runtime(
        &self,
        backend: &str,
        app_handle: &AppHandle,
    ) -> Result<String, String> {
        let backend = if backend.eq_ignore_ascii_case("cpu") {
            "cpu"
        } else {
            "vulkan"
        };
        let target_id = format!("runtime:{}", backend);
        let label = format!("llama-server ({})", backend.to_uppercase());

        let cancel = self.begin_download(&target_id)?;
        let res = self
            .download_runtime_inner(backend, &target_id, &label, app_handle, &cancel)
            .await;
        self.end_download();
        res
    }

    async fn download_runtime_inner(
        &self,
        backend: &str,
        target_id: &str,
        label: &str,
        app_handle: &AppHandle,
        cancel: &CancellationToken,
    ) -> Result<String, String> {
        emit_progress(
            app_handle,
            target_id,
            label,
            0,
            0,
            0.0,
            0.0,
            "поиск релиза...",
            "downloading",
            "Поиск свежей сборки llama.cpp на GitHub...",
        );

        let (asset_url, asset_name) = self.find_llama_cpp_asset(backend).await?;
        let runtime_dir = self.runtime_dir(backend);
        fs::create_dir_all(&runtime_dir).map_err(|e| e.to_string())?;
        let zip_path = runtime_dir.join(&asset_name);

        let dl_res = self
            .stream_download(&asset_url, &zip_path, target_id, label, 0, app_handle, cancel)
            .await;
        if let Err(e) = dl_res {
            let _ = fs::remove_file(&zip_path);
            return Err(e);
        }

        emit_progress(
            app_handle,
            target_id,
            label,
            100,
            100,
            100.0,
            0.0,
            "распаковка...",
            "extracting",
            &format!("Распаковка {}...", asset_name),
        );

        let zip_clone = zip_path.clone();
        let out_dir = runtime_dir.clone();
        tokio::task::spawn_blocking(move || extract_archive(&zip_clone, &out_dir))
            .await
            .map_err(|e| e.to_string())??;

        let _ = fs::remove_file(&zip_path);

        let bin = self.server_binary_path(backend);
        if !bin.exists() {
            return Err("Архив распакован, но llama-server не найден внутри.".to_string());
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(meta) = fs::metadata(&bin) {
                let mut perms = meta.permissions();
                perms.set_mode(0o755);
                let _ = fs::set_permissions(&bin, perms);
            }
        }

        emit_progress(
            app_handle,
            target_id,
            label,
            100,
            100,
            100.0,
            0.0,
            "готово",
            "done",
            "Движок llama-server успешно установлен!",
        );
        Ok(bin.to_string_lossy().to_string())
    }

    async fn find_llama_cpp_asset(&self, backend: &str) -> Result<(String, String), String> {
        let resp = self
            .http
            .get("https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=10")
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            .map_err(|e| format!("Ошибка GitHub API: {}", e))?;

        if !resp.status().is_success() {
            return Err(format!("GitHub API вернул статус {}", resp.status()));
        }

        let releases: Value = resp
            .json()
            .await
            .map_err(|e| format!("Ошибка парсинга ответа GitHub: {}", e))?;

        let arr = releases
            .as_array()
            .ok_or_else(|| "Некорректный формат релизов GitHub".to_string())?;

        let needle = if cfg!(target_os = "windows") {
            if backend == "vulkan" {
                "win-vulkan-x64.zip"
            } else {
                "win-cpu-x64.zip"
            }
        } else if backend == "vulkan" {
            "ubuntu-vulkan-x64.tar.gz"
        } else {
            "ubuntu-x64.tar.gz"
        };

        for rel in arr {
            if let Some(assets) = rel.get("assets").and_then(|v| v.as_array()) {
                for asset in assets {
                    let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    let url = asset
                        .get("browser_download_url")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    if name.contains(needle) && !url.is_empty() {
                        return Ok((url.to_string(), name.to_string()));
                    }
                }
            }
        }

        Err(format!(
            "Не найден готовый архив llama.cpp для платформы ({})",
            needle
        ))
    }

    pub async fn download_model(
        &self,
        preset_id: &str,
        app_handle: &AppHandle,
    ) -> Result<String, String> {
        let preset = Self::find_preset(preset_id)
            .ok_or_else(|| format!("Модель не найдена: {}", preset_id))?;

        let cancel = self.begin_download(preset_id)?;
        let final_path = self.model_path_for_preset(&preset);
        let partial_path = self.models_dir().join(format!("{}.part", preset.filename));

        let res = self
            .stream_download(
                &preset.download_url,
                &partial_path,
                &preset.id,
                &preset.name,
                preset.size_bytes,
                app_handle,
                &cancel,
            )
            .await;

        let final_res = match res {
            Ok(()) => {
                if final_path.exists() {
                    let _ = fs::remove_file(&final_path);
                }
                fs::rename(&partial_path, &final_path).map_err(|e| e.to_string())?;
                emit_progress(
                    app_handle,
                    &preset.id,
                    &preset.name,
                    preset.size_bytes,
                    preset.size_bytes,
                    100.0,
                    0.0,
                    "готово",
                    "done",
                    &format!("Модель «{}» скачана и готова к работе!", preset.name),
                );
                Ok(final_path.to_string_lossy().to_string())
            }
            Err(e) => Err(e),
        };

        self.end_download();
        final_res
    }

    fn begin_download(&self, target_id: &str) -> Result<CancellationToken, String> {
        let mut active = self.downloading_id.write();
        if active.is_some() {
            return Err("Уже идёт другая загрузка. Дождитесь завершения или отмените её.".to_string());
        }
        let token = CancellationToken::new();
        *active = Some(target_id.to_string());
        *self.download_cancel.write() = Some(token.clone());
        Ok(token)
    }

    fn end_download(&self) {
        *self.downloading_id.write() = None;
        *self.download_cancel.write() = None;
    }

    #[allow(clippy::too_many_arguments)]
    async fn stream_download(
        &self,
        url: &str,
        dest_path: &Path,
        target_id: &str,
        label: &str,
        expected_size: u64,
        app_handle: &AppHandle,
        cancel: &CancellationToken,
    ) -> Result<(), String> {
        if let Some(parent) = dest_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }

        let mut existing_bytes = fs::metadata(dest_path).map(|m| m.len()).unwrap_or(0);
        if expected_size > 0 && existing_bytes >= expected_size {
            return Ok(());
        }

        let mut req = self.http.get(url);
        if existing_bytes > 0 {
            req = req.header("Range", format!("bytes={}-", existing_bytes));
        }

        let mut resp = req
            .send()
            .await
            .map_err(|e| {
                emit_progress(app_handle, target_id, label, existing_bytes, expected_size, 0.0, 0.0, "", "error", &e.to_string());
                format!("Ошибка сети: {}", e)
            })?;

        let status = resp.status();
        let append = status.as_u16() == 206;
        if !status.is_success() {
            if status.as_u16() == 416 && existing_bytes > 0 {
                // Range not satisfiable -> restart cleanly
                let _ = fs::remove_file(dest_path);
                existing_bytes = 0;
                resp = self
                    .http
                    .get(url)
                    .send()
                    .await
                    .map_err(|e| format!("Ошибка сети: {}", e))?;
                if !resp.status().is_success() {
                    let msg = format!("Сервер вернул ошибку {}", resp.status());
                    emit_progress(app_handle, target_id, label, 0, expected_size, 0.0, 0.0, "", "error", &msg);
                    return Err(msg);
                }
            } else {
                let msg = format!("Сервер вернул ошибку {}", status);
                emit_progress(app_handle, target_id, label, existing_bytes, expected_size, 0.0, 0.0, "", "error", &msg);
                return Err(msg);
            }
        }

        let content_len = resp.content_length().unwrap_or(0);
        let total_bytes = if append {
            existing_bytes + content_len
        } else if content_len > 0 {
            content_len
        } else {
            expected_size
        };

        let mut file = if append {
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dest_path)
                .map_err(|e| e.to_string())?
        } else {
            existing_bytes = 0;
            File::create(dest_path).map_err(|e| e.to_string())?
        };

        let mut downloaded = existing_bytes;
        let session_start_bytes = downloaded;
        let start = Instant::now();
        let mut last_emit = Instant::now() - Duration::from_secs(1);

        loop {
            if cancel.is_cancelled() {
                let _ = file.flush();
                emit_progress(
                    app_handle,
                    target_id,
                    label,
                    downloaded,
                    total_bytes,
                    calc_percent(downloaded, total_bytes),
                    0.0,
                    "пауза",
                    "cancelled",
                    "Загрузка приостановлена (можно докачать позже).",
                );
                return Err("Загрузка отменена пользователем".to_string());
            }

            let chunk = tokio::select! {
                _ = cancel.cancelled() => {
                    let _ = file.flush();
                    emit_progress(
                        app_handle,
                        target_id,
                        label,
                        downloaded,
                        total_bytes,
                        calc_percent(downloaded, total_bytes),
                        0.0,
                        "пауза",
                        "cancelled",
                        "Загрузка приостановлена (можно докачать позже).",
                    );
                    return Err("Загрузка отменена пользователем".to_string());
                }
                c = resp.chunk() => c,
            };

            match chunk {
                Ok(Some(bytes)) => {
                    file.write_all(&bytes).map_err(|e| e.to_string())?;
                    downloaded += bytes.len() as u64;

                    if last_emit.elapsed() >= Duration::from_millis(200) {
                        let elapsed = start.elapsed().as_secs_f64().max(0.05);
                        let speed_bps = (downloaded - session_start_bytes) as f64 / elapsed;
                        let speed_mb_s = speed_bps / (1024.0 * 1024.0);
                        let remaining = total_bytes.saturating_sub(downloaded);
                        let eta_secs = if speed_bps > 1.0 {
                            remaining as f64 / speed_bps
                        } else {
                            0.0
                        };
                        emit_progress(
                            app_handle,
                            target_id,
                            label,
                            downloaded,
                            total_bytes,
                            calc_percent(downloaded, total_bytes),
                            speed_mb_s,
                            &format_eta(eta_secs),
                            "downloading",
                            &format!(
                                "{:.2} / {:.2} ГБ ({:.1} МБ/с)",
                                downloaded as f64 / 1_073_741_824.0,
                                total_bytes as f64 / 1_073_741_824.0,
                                speed_mb_s
                            ),
                        );
                        last_emit = Instant::now();
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    let _ = file.flush();
                    let msg = format!("Обрыв загрузки: {}", e);
                    emit_progress(app_handle, target_id, label, downloaded, total_bytes, calc_percent(downloaded, total_bytes), 0.0, "", "error", &msg);
                    return Err(msg);
                }
            }
        }

        file.flush().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn ensure_server_running(
        &self,
        model_id: &str,
        custom_path: &str,
        requested_backend: &str,
        parallel: usize,
        gpu_layers: i32,
        on_log: Option<&(dyn Fn(String, String) + Send + Sync)>,
    ) -> Result<LocalServerStatus, String> {
        let backend = self.resolve_backend(requested_backend);
        let (resolved_id, model_name, model_path, prompt_style, is_moe) =
            self.resolve_model_info(model_id, custom_path)?;

        let current = self.get_server_status();
        if current.running && current.model_id == resolved_id && current.backend == backend {
            return Ok(current);
        }

        if current.running {
            self.stop_server();
        }

        if !self.is_runtime_installed(&backend) {
            return Err(format!(
                "Движок llama-server ({}) ещё не установлен. Откройте вкладку «ЛОКАЛЬНЫЙ ИИ» и нажмите «Установить движок».",
                backend.to_uppercase()
            ));
        }

        let bin_path = self.server_binary_path(&backend);
        let port = pick_free_port()?;
        let effective_parallel = if prompt_style == "json_batch" {
            parallel.clamp(1, 2)
        } else if backend == "cpu" {
            parallel.clamp(1, 2)
        } else {
            parallel.clamp(1, 6)
        };
        let ctx_size = if prompt_style == "json_batch" {
            4096 * effective_parallel
        } else {
            1024 * effective_parallel.max(2)
        };
        let threads = self.hardware.cpu_cores.max(2);

        if let Some(log) = on_log {
            log(
                format!(
                    "[ЛОКАЛКА] Запуск «{}» ({}, порт {}, слотов: {}, контекст: {})...",
                    model_name,
                    backend.to_uppercase(),
                    port,
                    effective_parallel,
                    ctx_size
                ),
                "cyan".to_string(),
            );
        }

        let mut cmd = Command::new(&bin_path);
        cmd.arg("-m")
            .arg(&model_path)
            .arg("--host")
            .arg("127.0.0.1")
            .arg("--port")
            .arg(port.to_string())
            .arg("-c")
            .arg(ctx_size.to_string())
            .arg("-np")
            .arg(effective_parallel.to_string())
            .arg("-t")
            .arg(threads.to_string())
            .arg("--cont-batching")
            .arg("--kv-unified")
            .arg("--cache-prompt")
            .arg("--cache-reuse")
            .arg("64")
            .arg("--flash-attn")
            .arg("auto")
            .arg("--no-webui");

        if backend == "cpu" {
            cmd.arg("-ngl").arg("0");
        } else {
            let ngl = if gpu_layers < 0 { 99 } else { gpu_layers };
            cmd.arg("-ngl").arg(ngl.to_string());
            if is_moe && self.hardware.vram_gb > 0.0 {
                let model_gb = fs::metadata(&model_path)
                    .map(|m| m.len() as f64 / 1_073_741_824.0)
                    .unwrap_or(0.0);
                if model_gb > self.hardware.vram_gb * 0.85 {
                    cmd.arg("--cpu-moe");
                    if let Some(log) = on_log {
                        log(
                            "   [MoE] Модель больше VRAM — эксперты выгружены в RAM (--cpu-moe).".to_string(),
                            "yellow".to_string(),
                        );
                    }
                }
            }
        }

        let log_file_path = self.base_dir.join("llama-server.log");
        let stderr_file = File::create(&log_file_path).ok();
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr_file.map(Stdio::from).unwrap_or_else(Stdio::null));

        if let Some(parent) = bin_path.parent() {
            cmd.current_dir(parent);
            #[cfg(target_os = "linux")]
            {
                let mut ld_path = parent.to_string_lossy().to_string();
                if let Ok(existing) = std::env::var("LD_LIBRARY_PATH") {
                    if !existing.is_empty() {
                        ld_path = format!("{}:{}", ld_path, existing);
                    }
                }
                cmd.env("LD_LIBRARY_PATH", ld_path);
            }
        }

        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let child = cmd
            .spawn()
            .map_err(|e| format!("Не удалось запустить llama-server: {}", e))?;

        {
            let mut guard = self.server.lock();
            *guard = Some(RunningServer {
                child,
                port,
                model_id: resolved_id.clone(),
                model_name: model_name.clone(),
                backend: backend.clone(),
                parallel: effective_parallel,
                prompt_style: prompt_style.clone(),
            });
        }

        // Wait for /health
        let health_url = format!("http://127.0.0.1:{}/health", port);
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            if Instant::now() > deadline {
                self.stop_server();
                return Err("Таймаут запуска llama-server (120 сек). Проверьте llama-server.log".to_string());
            }

            {
                let mut guard = self.server.lock();
                if let Some(srv) = guard.as_mut() {
                    if let Ok(Some(exit)) = srv.child.try_wait() {
                        *guard = None;
                        let tail = read_log_tail(&log_file_path, 600);
                        return Err(format!(
                            "llama-server завершился с кодом {}. {}",
                            exit, tail
                        ));
                    }
                } else {
                    return Err("llama-server был остановлен во время загрузки".to_string());
                }
            }

            if let Ok(resp) = self
                .http
                .get(&health_url)
                .timeout(Duration::from_secs(2))
                .send()
                .await
            {
                if resp.status().is_success() {
                    break;
                }
            }

            tokio::time::sleep(Duration::from_millis(400)).await;
        }

        if let Some(log) = on_log {
            log(
                format!("[ЛОКАЛКА] Модель «{}» загружена и готова!", model_name),
                "green".to_string(),
            );
        }

        Ok(self.get_server_status())
    }

    pub fn stop_server(&self) {
        let mut guard = self.server.lock();
        if let Some(mut srv) = guard.take() {
            let _ = srv.child.kill();
            let _ = srv.child.wait();
        }
    }

    pub async fn run_speed_test(
        &self,
        model_id: &str,
        custom_path: &str,
        requested_backend: &str,
        parallel: usize,
        gpu_layers: i32,
    ) -> Result<SpeedTestResult, String> {
        let srv = self
            .ensure_server_running(model_id, custom_path, requested_backend, parallel, gpu_layers, None)
            .await?;

        let test_lines = vec![
            "Iron Ingot",
            "Right-click to open the energy generator interface.",
            "Requires 500 RF/t to smelt raw copper ore.",
            "Crafting Table Upgrade",
            "Hold Shift to view advanced tooltip details.",
        ];

        let client = Client::builder()
            .timeout(Duration::from_secs(90))
            .build()
            .unwrap_or_default();

        let start = Instant::now();
        let mut total_tokens: u64 = 0;
        let mut samples = Vec::new();

        if srv.prompt_style == "hy_mt" || srv.prompt_style == "translategemma" {
            for line in &test_lines {
                let prompt = if srv.prompt_style == "hy_mt" {
                    format!(
                        "Translate the following segment into Russian, without additional explanation.\n{}",
                        line
                    )
                } else {
                    format!(
                        "You are a professional English (en) to Russian (ru) translator. Your goal is to accurately convey the meaning and nuances of the original English text while adhering to Russian grammar, vocabulary, and cultural sensitivities. Produce only the Russian translation, without any additional explanations or commentary. Please translate the following English text into Russian:\n\n{}",
                        line
                    )
                };

                let body = json!({
                    "messages": [{ "role": "user", "content": prompt }],
                    "temperature": 0.0,
                    "max_tokens": 128
                });

                let resp = client
                    .post(&srv.url)
                    .json(&body)
                    .send()
                    .await
                    .map_err(|e| format!("Ошибка теста: {}", e))?;
                let val: Value = resp.json().await.map_err(|e| e.to_string())?;
                let content = val
                    .pointer("/choices/0/message/content")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                total_tokens += val
                    .pointer("/usage/completion_tokens")
                    .and_then(|v| v.as_u64())
                    .unwrap_or_else(|| content.split_whitespace().count() as u64 + 1);
                samples.push(SpeedTestSample {
                    source: line.to_string(),
                    translated: content,
                });
            }
        } else {
            let mut payload = serde_json::Map::new();
            for (i, line) in test_lines.iter().enumerate() {
                payload.insert(i.to_string(), Value::String(line.to_string()));
            }
            let prompt = format!(
                "You are a professional Minecraft localizer. Translate JSON string values from English to Russian.\nRULES:\n1. Keep JSON keys unchanged.\n2. Return ONLY a valid JSON object.\n\n{}",
                serde_json::to_string(&payload).unwrap_or_default()
            );
            let body = json!({
                "messages": [{ "role": "user", "content": prompt }],
                "temperature": 0.0,
                "max_tokens": 512,
                "response_format": { "type": "json_object" }
            });
            let resp = client
                .post(&srv.url)
                .json(&body)
                .send()
                .await
                .map_err(|e| format!("Ошибка теста: {}", e))?;
            let val: Value = resp.json().await.map_err(|e| e.to_string())?;
            let content = val
                .pointer("/choices/0/message/content")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            total_tokens = val
                .pointer("/usage/completion_tokens")
                .and_then(|v| v.as_u64())
                .unwrap_or_else(|| content.split_whitespace().count() as u64 + 1);

            let parsed: Option<Value> = extract_json_object(content)
                .and_then(|s| serde_json::from_str::<Value>(s).ok());
            for (i, line) in test_lines.iter().enumerate() {
                let translated = parsed
                    .as_ref()
                    .and_then(|v| v.get(&i.to_string()))
                    .and_then(|v| v.as_str())
                    .unwrap_or("(ошибка JSON)")
                    .to_string();
                samples.push(SpeedTestSample {
                    source: line.to_string(),
                    translated,
                });
            }
        }

        let elapsed_ms = start.elapsed().as_millis() as u64;
        let elapsed_s = (elapsed_ms as f64 / 1000.0).max(0.01);

        Ok(SpeedTestResult {
            model_name: srv.model_name,
            backend: srv.backend,
            elapsed_ms,
            strings_count: test_lines.len(),
            strings_per_sec: test_lines.len() as f64 / elapsed_s,
            tokens_per_sec: total_tokens as f64 / elapsed_s,
            samples,
        })
    }
}

impl Drop for LocalLlmManager {
    fn drop(&mut self) {
        self.stop_server();
    }
}

pub fn strip_thinking_tags(text: &str) -> String {
    let mut out = text.to_string();
    while let Some(start) = out.find("<think>") {
        if let Some(end) = out[start..].find("</think>") {
            out.replace_range(start..start + end + "</think>".len(), "");
        } else {
            out.truncate(start);
            break;
        }
    }
    out.trim().to_string()
}

pub fn extract_json_object(text: &str) -> Option<&str> {
    let cleaned = text.trim();
    let start = cleaned.find('{')?;
    let end = cleaned.rfind('}')?;
    if end >= start {
        Some(&cleaned[start..=end])
    } else {
        None
    }
}

fn pick_free_port() -> Result<u16, String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    Ok(port)
}

fn read_log_tail(path: &Path, max_chars: usize) -> String {
    let Ok(content) = fs::read_to_string(path) else {
        return String::new();
    };
    let trimmed = content.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        let chars: Vec<char> = trimmed.chars().collect();
        chars[chars.len() - max_chars..].iter().collect()
    }
}

fn extract_archive(archive_path: &Path, out_dir: &Path) -> Result<(), String> {
    let name_lower = archive_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_lowercase();

    if name_lower.ends_with(".tar.gz") || name_lower.ends_with(".tgz") {
        let status = Command::new("tar")
            .args(["-xzf"])
            .arg(archive_path)
            .arg("-C")
            .arg(out_dir)
            .status()
            .map_err(|e| format!("Ошибка запуска tar: {}", e))?;
        if !status.success() {
            return Err(format!("tar завершился с кодом {}", status));
        }
        return Ok(());
    }

    let file = File::open(archive_path).map_err(|e| e.to_string())?;
    let mut archive = ZipArchive::new(file).map_err(|e| format!("Ошибка открытия ZIP: {}", e))?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel_path) = entry.enclosed_name() else {
            continue;
        };
        let target = out_dir.join(rel_path);
        if entry.is_dir() {
            fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut outfile = File::create(&target).map_err(|e| e.to_string())?;
            io::copy(&mut entry, &mut outfile).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn calc_percent(done: u64, total: u64) -> f64 {
    if total == 0 {
        return 0.0;
    }
    ((done as f64 / total as f64) * 100.0).clamp(0.0, 100.0)
}

fn format_eta(seconds: f64) -> String {
    if seconds <= 0.0 || !seconds.is_finite() {
        return "расчёт...".to_string();
    }
    if seconds < 60.0 {
        format!("≈ {} сек", seconds.round() as u64)
    } else if seconds < 3600.0 {
        format!(
            "≈ {} мин {} сек",
            (seconds / 60.0).floor() as u64,
            (seconds % 60.0).round() as u64
        )
    } else {
        format!(
            "≈ {} ч {} мин",
            (seconds / 3600.0).floor() as u64,
            ((seconds % 3600.0) / 60.0).floor() as u64
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_progress(
    app_handle: &AppHandle,
    target_id: &str,
    label: &str,
    downloaded_bytes: u64,
    total_bytes: u64,
    percent: f64,
    speed_mb_s: f64,
    eta: &str,
    status: &str,
    message: &str,
) {
    let _ = app_handle.emit(
        "local-llm-download-progress",
        LocalDownloadProgress {
            target_id: target_id.to_string(),
            label: label.to_string(),
            downloaded_bytes,
            total_bytes,
            percent,
            speed_mb_s,
            eta: eta.to_string(),
            status: status.to_string(),
            message: message.to_string(),
        },
    );
}

#[cfg(target_os = "windows")]
fn detect_hardware() -> HardwareInfo {
    let ps_script = r#"
$cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
$cs = Get-CimInstance Win32_ComputerSystem
$os = Get-CimInstance Win32_OperatingSystem
$gpu = Get-CimInstance Win32_VideoController | Sort-Object AdapterRAM -Descending | Select-Object -First 1
$vram = 0
$regGpus = Get-ItemProperty 'HKLM:\SYSTEM\ControlSet001\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\00*' -ErrorAction SilentlyContinue
foreach ($rg in $regGpus) {
  $q = $rg.'HardwareInformation.qwMemorySize'
  if ($q -and [uint64]$q -gt $vram) { $vram = [uint64]$q }
}
if ($vram -eq 0 -and $gpu -and $gpu.AdapterRAM) { $vram = [uint64]$gpu.AdapterRAM }
@{
  cpu_name = if ($cpu) { ($cpu.Name -replace '\s+',' ').Trim() } else { 'Unknown CPU' }
  cpu_cores = if ($cpu) { [int]$cpu.NumberOfCores } else { 4 }
  cpu_threads = if ($cpu) { [int]$cpu.NumberOfLogicalProcessors } else { 4 }
  ram_total_gb = [math]::Round($cs.TotalPhysicalMemory / 1GB, 1)
  ram_free_gb = [math]::Round($os.FreePhysicalMemory / 1MB, 1)
  gpu_name = if ($gpu) { $gpu.Name.Trim() } else { 'Не определена' }
  vram_gb = [math]::Round($vram / 1GB, 1)
} | ConvertTo-Json -Compress
"#;

    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", ps_script])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);

    if let Ok(output) = cmd.output() {
        if let Ok(text) = String::from_utf8(output.stdout) {
            if let Ok(val) = serde_json::from_str::<Value>(text.trim()) {
                let vram_gb = val.get("vram_gb").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let gpu_name = val
                    .get("gpu_name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Не определена")
                    .to_string();
                let rec = if vram_gb >= 2.0 { "vulkan" } else { "cpu" };
                return HardwareInfo {
                    cpu_name: val
                        .get("cpu_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("CPU")
                        .to_string(),
                    cpu_cores: val.get("cpu_cores").and_then(|v| v.as_u64()).unwrap_or(4) as usize,
                    cpu_threads: val.get("cpu_threads").and_then(|v| v.as_u64()).unwrap_or(4) as usize,
                    ram_total_gb: val.get("ram_total_gb").and_then(|v| v.as_f64()).unwrap_or(8.0),
                    ram_free_gb: val.get("ram_free_gb").and_then(|v| v.as_f64()).unwrap_or(4.0),
                    gpu_name,
                    vram_gb,
                    recommended_backend: rec.to_string(),
                };
            }
        }
    }

    HardwareInfo {
        cpu_name: "Не определён".to_string(),
        cpu_cores: 4,
        cpu_threads: 8,
        ram_total_gb: 8.0,
        ram_free_gb: 4.0,
        gpu_name: "Не определена".to_string(),
        vram_gb: 0.0,
        recommended_backend: "vulkan".to_string(),
    }
}

#[cfg(not(target_os = "windows"))]
fn detect_hardware() -> HardwareInfo {
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let mut ram_total_gb = 8.0;
    let mut ram_free_gb = 4.0;
    if let Ok(meminfo) = fs::read_to_string("/proc/meminfo") {
        for line in meminfo.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                if let Some(kb) = rest.split_whitespace().next().and_then(|s| s.parse::<f64>().ok()) {
                    ram_total_gb = (kb / 1_048_576.0 * 10.0).round() / 10.0;
                }
            } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
                if let Some(kb) = rest.split_whitespace().next().and_then(|s| s.parse::<f64>().ok()) {
                    ram_free_gb = (kb / 1_048_576.0 * 10.0).round() / 10.0;
                }
            }
        }
    }

    let mut gpu_name = if Path::new("/dev/dri/renderD128").exists() {
        "GPU с поддержкой Vulkan (авто)".to_string()
    } else {
        "Не определена".to_string()
    };
    let mut vram_gb = 0.0;

    if let Ok(output) = Command::new("nvidia-smi")
        .args(["--query-gpu=name,memory.total", "--format=csv,noheader,nounits"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    {
        if output.status.success() {
            if let Ok(text) = String::from_utf8(output.stdout) {
                if let Some(first) = text.lines().next() {
                    if let Some((name, mem_mb)) = first.split_once(',') {
                        gpu_name = name.trim().to_string();
                        if let Ok(mb) = mem_mb.trim().parse::<f64>() {
                            vram_gb = (mb / 1024.0 * 10.0).round() / 10.0;
                        }
                    }
                }
            }
        }
    }

    let recommended_backend = if vram_gb >= 2.0 || Path::new("/dev/dri/renderD128").exists() {
        "vulkan".to_string()
    } else {
        "cpu".to_string()
    };

    HardwareInfo {
        cpu_name: "CPU".to_string(),
        cpu_cores: (threads / 2).max(1),
        cpu_threads: threads,
        ram_total_gb,
        ram_free_gb,
        gpu_name,
        vram_gb,
        recommended_backend,
    }
}
