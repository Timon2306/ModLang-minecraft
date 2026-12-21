use std::sync::Arc;
use tauri::{AppHandle, State};

use crate::core::local_llm::{LocalLlmOverview, LocalServerStatus, SpeedTestResult};
use crate::state::job_runner::AppState;

#[tauri::command]
pub fn get_local_llm_overview_cmd(state: State<'_, Arc<AppState>>) -> LocalLlmOverview {
    let backend = state.config.read().local_backend.clone();
    state.local_llm.get_overview(&backend)
}

#[tauri::command]
pub async fn download_local_runtime_cmd(
    app_handle: AppHandle,
    state: State<'_, Arc<AppState>>,
    backend: String,
) -> Result<String, String> {
    let manager = state.local_llm.clone();
    manager.download_runtime(&backend, &app_handle).await
}

#[tauri::command]
pub async fn download_local_model_cmd(
    app_handle: AppHandle,
    state: State<'_, Arc<AppState>>,
    preset_id: String,
) -> Result<String, String> {
    let manager = state.local_llm.clone();
    manager.download_model(&preset_id, &app_handle).await
}

#[tauri::command]
pub fn cancel_local_download_cmd(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state.local_llm.cancel_download();
    Ok(())
}

#[tauri::command]
pub fn delete_local_model_cmd(
    state: State<'_, Arc<AppState>>,
    preset_id: String,
) -> Result<(), String> {
    state.local_llm.delete_model(&preset_id)
}

#[tauri::command]
pub fn delete_local_runtime_cmd(
    state: State<'_, Arc<AppState>>,
    backend: String,
) -> Result<(), String> {
    state.local_llm.delete_runtime(&backend)
}

#[tauri::command]
pub async fn start_local_server_cmd(
    state: State<'_, Arc<AppState>>,
    model_id: Option<String>,
) -> Result<LocalServerStatus, String> {
    let cfg = state.config.read().clone();
    let target_model = model_id.unwrap_or_else(|| cfg.local_model_id.clone());
    let manager = state.local_llm.clone();
    manager
        .ensure_server_running(
            &target_model,
            &cfg.local_custom_path,
            &cfg.local_backend,
            cfg.local_parallel,
            cfg.local_gpu_layers,
            None,
        )
        .await
}

#[tauri::command]
pub fn stop_local_server_cmd(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state.local_llm.stop_server();
    Ok(())
}

#[tauri::command]
pub async fn test_local_llm_speed_cmd(
    state: State<'_, Arc<AppState>>,
    model_id: Option<String>,
) -> Result<SpeedTestResult, String> {
    let cfg = state.config.read().clone();
    let target_model = model_id.unwrap_or_else(|| cfg.local_model_id.clone());
    let manager = state.local_llm.clone();
    manager
        .run_speed_test(
            &target_model,
            &cfg.local_custom_path,
            &cfg.local_backend,
            cfg.local_parallel,
            cfg.local_gpu_layers,
        )
        .await
}

#[tauri::command]
pub fn open_local_models_folder_cmd(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let path = state.local_llm.models_dir();
    let _ = std::fs::create_dir_all(&path);
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer").arg(&path).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(&path).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(&path).spawn();
    }
    Ok(())
}
