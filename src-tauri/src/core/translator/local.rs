use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::Client;
use serde_json::{json, Value};
use tokio::sync::Semaphore;

use crate::core::constants::LanguageInfo;
use crate::core::local_llm::{extract_json_object, strip_thinking_tags};
use crate::core::sanitizer::polish_translation;
use crate::core::shield::{placeholders_match, unmask_translation};
use crate::core::translator::traits::{EngineCallbacks, EngineItem, TranslationEngine};

pub struct LocalEngine {
    client: Client,
    api_url: String,
    model_name: String,
    prompt_style: String, // "hy_mt" | "translategemma" | "json_batch"
    parallel: usize,
    context: String,
    dictionary: HashMap<String, String>,
}

impl LocalEngine {
    pub fn new(
        api_url: String,
        model_name: String,
        prompt_style: String,
        parallel: usize,
        context: String,
        dictionary: HashMap<String, String>,
    ) -> Self {
        let client = Client::builder()
            .timeout(Duration::from_secs(180))
            .build()
            .unwrap_or_default();

        Self {
            client,
            api_url,
            model_name,
            prompt_style,
            parallel: parallel.max(1),
            context,
            dictionary,
        }
    }

    fn build_json_prompt(&self, payload: &serde_json::Map<String, Value>, target_lang: &LanguageInfo) -> String {
        let blob = serde_json::to_string(payload).unwrap_or_default();
        let ctx_line = if !self.context.is_empty() {
            format!(" Context: Minecraft mod/file «{}».", self.context)
        } else {
            String::new()
        };

        format!(
            "Translate the JSON string values from English to {}.{}\n\
            RULES:\n\
            1. Keep the exact same numeric JSON keys.\n\
            2. Preserve every [#N#] marker exactly (never delete, rename, or duplicate).\n\
            3. Use natural Minecraft terminology.\n\
            4. Output ONLY a valid JSON object.\n\n{}",
            target_lang.name, ctx_line, blob
        )
    }

    async fn call_chat(&self, prompt: &str, max_tokens: u32, json_mode: bool) -> Result<String, String> {
        let mut body = json!({
            "messages": [
                { "role": "user", "content": prompt }
            ],
            "temperature": 0.0,
            "max_tokens": max_tokens,
            "cache_prompt": true
        });

        if json_mode {
            body["response_format"] = json!({ "type": "json_object" });
        }

        let resp = self
            .client
            .post(&self.api_url)
            .header("Content-Type", "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|e| e.to_string())?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(format!("llama-server {}: {}", status, text));
        }

        let json_val = resp.json::<Value>().await.map_err(|e| e.to_string())?;
        let content = json_val
            .pointer("/choices/0/message/content")
            .and_then(|c| c.as_str())
            .ok_or_else(|| "Пустой ответ от llama-server".to_string())?;

        Ok(strip_thinking_tags(content))
    }

    async fn translate_single_parallel(
        &self,
        items: &HashMap<String, EngineItem>,
        target_lang: &LanguageInfo,
        callbacks: &EngineCallbacks,
    ) -> HashMap<String, String> {
        // Deduplicate by masked string so identical phrases are translated only once
        let mut unique_groups: HashMap<String, Vec<String>> = HashMap::new();
        for (k, item) in items {
            unique_groups
                .entry(item.masked.clone())
                .or_default()
                .push(k.clone());
        }

        let unique_list: Vec<(String, Vec<String>)> = unique_groups.into_iter().collect();
        let total_unique = unique_list.len();
        let total_items = items.len();
        let done_unique = Arc::new(AtomicUsize::new(0));
        let done_items = Arc::new(AtomicUsize::new(0));
        let failed_count = Arc::new(AtomicUsize::new(0));
        let started = Instant::now();
        let semaphore = Arc::new(Semaphore::new(self.parallel.max(1)));

        let mut tasks = Vec::with_capacity(total_unique);

        for (masked_text, keys) in unique_list {
            let sem = semaphore.clone();
            let cb = callbacks.clone();
            let api_url = self.api_url.clone();
            let client = self.client.clone();
            let prompt_style = self.prompt_style.clone();
            let lang = target_lang.clone();
            let done_u = done_unique.clone();
            let done_i = done_items.clone();
            let failed = failed_count.clone();
            let model_name = self.model_name.clone();
            let keys_len = keys.len();

            let build_prompt = |strict: bool| -> String {
                if prompt_style == "hy_mt" {
                    // Keep the opening prefix identical across every request so --kv-unified reuses the KV cache
                    if masked_text.contains("[#") {
                        format!(
                            "Translate the following segment into {}, without additional explanation.\n{}{}",
                            lang.name,
                            if strict { "Preserve every [#N#] placeholder exactly.\n" } else { "" },
                            masked_text
                        )
                    } else {
                        format!(
                            "Translate the following segment into {}, without additional explanation.\n{}",
                            lang.name, masked_text
                        )
                    }
                } else {
                    format!(
                        "You are a professional English (en) to {} ({}) translator. Your goal is to accurately convey the meaning and nuances of the original English text while adhering to {} grammar, vocabulary, and cultural sensitivities. Produce only the {} translation, without any additional explanations or commentary. Please translate the following English text into {}:\n\n{}{}",
                        lang.name,
                        lang.api_code,
                        lang.name,
                        lang.name,
                        lang.name,
                        if strict && masked_text.contains("[#") { "Keep every [#N#] token exactly unchanged.\n" } else { "" },
                        masked_text
                    )
                }
            };

            let prompt_first = build_prompt(false);
            let prompt_retry = build_prompt(true);

            tasks.push(tokio::spawn(async move {
                let _permit = sem.acquire().await.ok()?;
                if !cb.should_run() {
                    return None;
                }
                cb.wait_if_paused().await;

                // Bound max_tokens proportionally to avoid runaway repetitions
                let est_tokens = (masked_text.chars().count() as u32).saturating_mul(2).max(64).min(1024);

                let mut translated: Option<String> = None;
                for attempt in 0..2 {
                    let prompt = if attempt == 0 { &prompt_first } else { &prompt_retry };
                    let body = json!({
                        "messages": [{ "role": "user", "content": prompt }],
                        "temperature": 0.0,
                        "max_tokens": est_tokens,
                        "cache_prompt": true
                    });

                    if let Ok(resp) = client
                        .post(&api_url)
                        .header("Content-Type", "application/json")
                        .json(&body)
                        .send()
                        .await
                    {
                        if resp.status().is_success() {
                            if let Ok(json_val) = resp.json::<Value>().await {
                                if let Some(content) = json_val
                                    .pointer("/choices/0/message/content")
                                    .and_then(|c| c.as_str())
                                {
                                    let cleaned = strip_thinking_tags(content);
                                    if !cleaned.is_empty() && placeholders_match(&cleaned, &masked_text) {
                                        translated = Some(cleaned);
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }

                let du = done_u.fetch_add(1, Ordering::SeqCst) + 1;
                let di = done_i.fetch_add(keys_len, Ordering::SeqCst) + keys_len;
                let elapsed = started.elapsed().as_secs_f64().max(0.05);
                let rate = di as f64 / elapsed;

                if du % 5 == 0 || du == total_unique {
                    cb.status(
                        format!(
                            "⚡ {}: {}/{} ({:.1} стр/с)",
                            model_name,
                            di.min(total_items),
                            total_items,
                            rate
                        ),
                        None,
                    );
                }

                if translated.is_none() {
                    failed.fetch_add(keys_len, Ordering::SeqCst);
                }
                translated.map(|t| (keys, t))
            }));
        }

        let mut results = HashMap::new();
        for task in tasks {
            if let Ok(Some((keys, raw_trans))) = task.await {
                for k in keys {
                    if let Some(item) = items.get(&k) {
                        let unmasked = unmask_translation(&raw_trans, &item.mapping);
                        let polished = polish_translation(&unmasked, &self.dictionary);
                        results.insert(k, polished);
                    }
                }
            }
        }

        let fails = failed_count.load(Ordering::SeqCst);
        if fails > 0 {
            callbacks.log(
                format!("   [ЛОКАЛКА] Пропущено {} строк (искажены маркеры / сбой, не кэшированы).", fails),
                "yellow",
            );
        }

        results
    }

    async fn translate_json_chunk_recursive(
        &self,
        chunk: &[(String, EngineItem)],
        target_lang: &LanguageInfo,
        callbacks: &EngineCallbacks,
        out: &mut HashMap<String, String>,
    ) {
        if chunk.is_empty() || !callbacks.should_run() {
            return;
        }
        callbacks.wait_if_paused().await;

        let mut payload = serde_json::Map::new();
        for (idx, (_, item)) in chunk.iter().enumerate() {
            payload.insert(idx.to_string(), Value::String(item.masked.clone()));
        }

        let total_chars: usize = chunk.iter().map(|(_, i)| i.masked.len()).sum();
        let max_tokens = (total_chars as u32).saturating_mul(2).max(256).min(3072);
        let prompt = self.build_json_prompt(&payload, target_lang);

        match self.call_chat(&prompt, max_tokens, true).await {
            Ok(content) => {
                if let Some(json_slice) = extract_json_object(&content) {
                    if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(json_slice) {
                        for (idx, (k, item)) in chunk.iter().enumerate() {
                            if let Some(trans_raw) = map.get(&idx.to_string()).and_then(|v| v.as_str()) {
                                let clean = trans_raw.trim();
                                if !clean.is_empty() && placeholders_match(clean, &item.masked) {
                                    let unmasked = unmask_translation(clean, &item.mapping);
                                    let polished = polish_translation(&unmasked, &self.dictionary);
                                    out.insert(k.clone(), polished);
                                }
                            }
                        }
                        return;
                    }
                }
            }
            Err(err) => {
                if chunk.len() == 1 {
                    callbacks.log(format!("   [ЛОКАЛКА] Ошибка строки: {}", err), "yellow");
                    return;
                }
            }
        }

        // Bisect failed chunk so 1 bad line never ruins the whole batch
        if chunk.len() > 1 {
            let mid = chunk.len() / 2;
            Box::pin(self.translate_json_chunk_recursive(&chunk[..mid], target_lang, callbacks, out)).await;
            Box::pin(self.translate_json_chunk_recursive(&chunk[mid..], target_lang, callbacks, out)).await;
        }
    }

    async fn translate_json_batches(
        &self,
        items: &HashMap<String, EngineItem>,
        target_lang: &LanguageInfo,
        callbacks: &EngineCallbacks,
    ) -> HashMap<String, String> {
        // Deduplicate by masked text and sort by original key so related strings stay together
        let mut key_order: Vec<&String> = items.keys().collect();
        key_order.sort();

        let mut dedup_map: HashMap<String, Vec<String>> = HashMap::new();
        let mut ordered_unique: Vec<(String, EngineItem)> = Vec::new();
        for k in key_order {
            let item = &items[k];
            let entry = dedup_map.entry(item.masked.clone()).or_default();
            if entry.is_empty() {
                ordered_unique.push((item.masked.clone(), item.clone()));
            }
            entry.push(k.clone());
        }

        let mut unique_results = HashMap::new();
        let chunk_size = 16usize;
        let total = ordered_unique.len();
        let started = Instant::now();
        let mut done = 0usize;

        for chunk in ordered_unique.chunks(chunk_size) {
            if !callbacks.should_run() {
                break;
            }
            self.translate_json_chunk_recursive(chunk, target_lang, callbacks, &mut unique_results)
                .await;
            done += chunk.len();
            let elapsed = started.elapsed().as_secs_f64().max(0.05);
            let rate = done as f64 / elapsed;
            callbacks.status(
                format!("⚡ {}: {}/{} ({:.1} стр/с)", self.model_name, done, total, rate),
                None,
            );
        }

        let mut final_results = HashMap::new();
        for (masked, keys) in dedup_map {
            if let Some(translated) = unique_results.get(&masked) {
                for k in keys {
                    final_results.insert(k, translated.clone());
                }
            }
        }
        final_results
    }
}

#[async_trait::async_trait]
impl TranslationEngine for LocalEngine {
    async fn translate_batch(
        &self,
        items: HashMap<String, EngineItem>,
        target_lang: &LanguageInfo,
        callbacks: &EngineCallbacks,
    ) -> HashMap<String, String> {
        if items.is_empty() {
            return HashMap::new();
        }

        if self.prompt_style == "hy_mt" || self.prompt_style == "translategemma" {
            self.translate_single_parallel(&items, target_lang, callbacks).await
        } else {
            self.translate_json_batches(&items, target_lang, callbacks).await
        }
    }
}
