export interface LanguageInfo {
  label: string;
  file_code: string;
  api_code: string;
  deepl_code: string;
  name: string;
  regex_pattern: string;
}

export interface PackFormat {
  rp: number;
  dp: number;
}

export interface AppConfig {
  mc_dir: string;
  theme: string;
  smart_glue: boolean;
  google_workers: number;
  google_delay_ms: number;
  
  // Gemini Settings
  gemini_api_key: string;
  gemini_model: string;
  gemini_delay_ms: number;

  // OpenAI / OpenRouter Settings
  openrouter_api_url: string;
  openrouter_api_key: string;
  openrouter_model: string;
  openrouter_site_url: string;
  openrouter_app_name: string;

  // DeepL Settings
  deepl_key: string;

  // OpenCode Go Settings
  opencode_api_key: string;
  opencode_model: string;

  // Local AI (llama.cpp / GGUF) Settings
  local_model_id: string;
  local_custom_path: string;
  local_backend: string;
  local_parallel: number;
  local_gpu_layers: number;
  local_keep_alive: boolean;

  // Translation Preferences
  target_language: string;
  mc_version: string;
  output_mode: string;
  pack_name: string;
  engine: string;
  google_mode: string;
  ai_mode: string;
  process_mode: string;
  translate_mods: boolean;
  translate_books: boolean;
  translate_quests: boolean;
}

export interface HardwareInfo {
  cpu_name: string;
  cpu_cores: number;
  cpu_threads: number;
  ram_total_gb: number;
  ram_free_gb: number;
  gpu_name: string;
  vram_gb: number;
  recommended_backend: string;
}

export interface LocalModelPreset {
  id: string;
  name: string;
  subtitle: string;
  description: string;
  architecture: string;
  is_moe: boolean;
  active_params: string;
  total_params: string;
  quant: string;
  prompt_style: string;
  filename: string;
  download_url: string;
  size_bytes: number;
  size_gb: number;
  min_vram_gb: number;
  min_ram_gb: number;
  badge: string;
  speed_hint: string;
  quality_hint: string;
  is_recommended: boolean;
}

export interface LocalModelStatus {
  preset: LocalModelPreset;
  downloaded: boolean;
  file_path: string;
  partial_bytes: number;
  fit_status: 'ideal' | 'tight' | 'too_big';
  fit_reason: string;
}

export interface LocalServerStatus {
  running: boolean;
  port: number;
  url: string;
  model_id: string;
  model_name: string;
  backend: string;
  parallel: number;
  prompt_style: string;
}

export interface LocalDownloadProgress {
  target_id: string;
  label: string;
  downloaded_bytes: number;
  total_bytes: number;
  percent: number;
  speed_mb_s: number;
  eta: string;
  status: 'downloading' | 'extracting' | 'done' | 'cancelled' | 'error';
  message: string;
}

export interface LocalLlmOverview {
  hardware: HardwareInfo;
  models_dir: string;
  runtime_dir: string;
  total_models_size_bytes: number;
  vulkan_installed: boolean;
  cpu_installed: boolean;
  active_backend: string;
  server: LocalServerStatus;
  models: LocalModelStatus[];
  is_downloading: boolean;
  downloading_id: string;
}

export interface SpeedTestSample {
  source: string;
  translated: string;
}

export interface SpeedTestResult {
  model_name: string;
  backend: string;
  elapsed_ms: number;
  strings_count: number;
  strings_per_sec: number;
  tokens_per_sec: number;
  samples: SpeedTestSample[];
}

export interface AnalysisRow {
  icon: string;
  name: string;
  kind: string;
  translated_count: number;
  total_count: number;
  percent: number;
}

export interface AnalysisResult {
  rows: AnalysisRow[];
  total_translated: number;
  total_strings: number;
  overall_percent: number;
}

export interface ProgressEvent {
  current: number;
  total: number;
  percent: number;
  eta: string;
  rate: number;
}

export interface LogEvent {
  message: string;
  color: string;
}

export interface CacheInfo {
  count: number;
  file_path: string;
  file_size_mb: number;
}

export interface ImportCacheResult {
  files_count: number;
  imported_total: number;
  added: number;
  updated: number;
  skipped_empty: number;
  total_after: number;
}

export interface StatusEvent {
  text: string;
  progress: number | null;
}
