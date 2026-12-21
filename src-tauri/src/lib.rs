use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::Manager;

pub mod commands;
pub mod core;
pub mod state;

use crate::commands::cache::*;
use crate::commands::glossary::*;
use crate::commands::local_llm::*;
use crate::commands::scan::*;
use crate::commands::settings::*;
use crate::commands::translate::*;
use crate::core::cache::TranslationCache;
use crate::core::config::AppConfig;
use crate::core::constants::{CACHE_FILE_STD, DICT_FILE, SETTINGS_FILE};
use crate::core::local_llm::LocalLlmManager;
use crate::state::job_runner::AppState;

fn resolve_data_dir(app_handle: &tauri::AppHandle) -> PathBuf {
    if let Ok(dir) = app_handle.path().app_data_dir() {
        let _ = fs::create_dir_all(&dir);
        return dir;
    }
    PathBuf::from(".")
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_shell::init())
        .setup(move |app| {
            let data_dir = resolve_data_dir(app.handle());
            let settings_path = data_dir.join(SETTINGS_FILE);
            let dictionary_path = data_dir.join(DICT_FILE);
            let cache_path = data_dir.join(CACHE_FILE_STD);

            // One-time migration from legacy CWD files (non-destructive)
            let legacy_settings = PathBuf::from(SETTINGS_FILE);
            if !settings_path.exists() && legacy_settings.exists() {
                let _ = fs::copy(&legacy_settings, &settings_path);
            }
            let legacy_dict = PathBuf::from(DICT_FILE);
            if !dictionary_path.exists() && legacy_dict.exists() {
                let _ = fs::copy(&legacy_dict, &dictionary_path);
            }

            let config = AppConfig::load(&settings_path);

            let dictionary = if dictionary_path.exists() {
                if let Ok(content) = fs::read_to_string(&dictionary_path) {
                    serde_json::from_str(&content)
                        .unwrap_or_else(|_| crate::core::constants::get_default_dictionary())
                } else {
                    crate::core::constants::get_default_dictionary()
                }
            } else {
                let default_dict = crate::core::constants::get_default_dictionary();
                if let Ok(json_str) = serde_json::to_string_pretty(&default_dict) {
                    let _ = fs::write(&dictionary_path, json_str);
                }
                default_dict
            };

            let (cache, _polished) = TranslationCache::new(&cache_path, &dictionary);
            // Safely merge legacy CWD cache into persistent app_data_dir cache if present
            cache.migrate_from_legacy(CACHE_FILE_STD);

            let base_dir = LocalLlmManager::resolve_base_dir(app.handle());
            let local_llm = Arc::new(LocalLlmManager::new(base_dir));
            let app_state = Arc::new(AppState::new(
                config,
                settings_path,
                cache,
                dictionary,
                dictionary_path,
                local_llm,
            ));
            app.manage(app_state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_languages_cmd,
            get_pack_formats_cmd,
            analyze_modpack_cmd,
            estimate_strings_cmd,
            start_translation_cmd,
            pause_translation_cmd,
            resume_translation_cmd,
            stop_translation_cmd,
            is_translation_running_cmd,
            open_resourcepack_folder_cmd,
            get_settings_cmd,
            save_settings_cmd,
            get_glossary_cmd,
            save_glossary_cmd,
            get_cache_stats_cmd,
            get_cache_info_cmd,
            clear_cache_cmd,
            export_cache_cmd,
            import_cache_cmd,
            open_cache_folder_cmd,
            get_local_llm_overview_cmd,
            download_local_runtime_cmd,
            download_local_model_cmd,
            cancel_local_download_cmd,
            delete_local_model_cmd,
            delete_local_runtime_cmd,
            start_local_server_cmd,
            stop_local_server_cmd,
            test_local_llm_speed_cmd,
            open_local_models_folder_cmd,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app_handle, event| {
            if let tauri::RunEvent::Exit = event {
                if let Some(state) = app_handle.try_state::<Arc<AppState>>() {
                    state.cache.save();
                    state.local_llm.stop_server();
                }
            }
        });
}
