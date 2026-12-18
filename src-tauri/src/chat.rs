use crate::{
    attachments,
    models::{ModelInfo, ReasoningInfo},
    state::AppState,
};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};
use tauri::Emitter;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub tokens: u64,
    pub tokens_per_second: f64,
    pub ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<u64>,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: String,
    pub role: Role,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachments: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_name: Option<String>,
    pub created_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stats: Option<Stats>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMeta {
    pub id: String,
    pub title: String,
    pub pinned: bool,
    pub created_at: u64,
    pub updated_at: u64,
    pub model_id: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Chat {
    #[serde(flatten)]
    pub meta: ChatMeta,
    pub system_prompt: String,
    pub messages: Vec<Message>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub temperature: Option<f64>,
    #[serde(default)]
    pub max_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<bool>,
}

impl Chat {
    pub(crate) fn migrate_thinking(&mut self) {
        if self.thinking.take() == Some(false) && self.effort.is_none() {
            self.effort = Some("off".into());
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatOptions {
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub temperature: Option<f64>,
    #[serde(default)]
    pub max_tokens: Option<u32>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InputMessage {
    role: Role,
    content: String,
    #[serde(default)]
    images: Vec<String>,
}

fn check_image_support(vision_active: bool, history: &[InputMessage]) -> Result<(), &'static str> {
    if !vision_active && history.iter().any(|message| !message.images.is_empty()) {
        return Err("Este modelo no tiene la visión activada.");
    }
    Ok(())
}

async fn input_message(app_dir: &Path, message: InputMessage) -> Result<Value, String> {
    let content = if message.images.is_empty() {
        Value::String(message.content)
    } else {
        let mut parts = vec![json!({"type": "text", "text": message.content})];
        for path in message.images {
            let url = attachments::data_url(app_dir, Path::new(&path)).await?;
            parts.push(json!({"type": "image_url", "image_url": {"url": url}}));
        }
        Value::Array(parts)
    };
    Ok(json!({"role": message.role, "content": content}))
}

pub fn messages(system: &str, history: impl IntoIterator<Item = Value>) -> Vec<Value> {
    let mut messages = Vec::new();
    if !system.is_empty() {
        messages.push(json!({ "role": "system", "content": system }));
    }
    messages.extend(history);
    messages
}

pub fn completions_url(model: &ModelInfo) -> String {
    format!(
        "http://127.0.0.1:{}/v1/chat/completions",
        model.port.expect("online model port")
    )
}

pub(crate) fn apply_options(
    body: &mut Value,
    options: &ChatOptions,
    reasoning: Option<&ReasoningInfo>,
) {
    if let Some(temperature) = options.temperature {
        body["temperature"] = json!(temperature);
    }
    if let Some(max_tokens) = options.max_tokens {
        body["max_tokens"] = json!(max_tokens);
    }
    let (Some(effort), Some(reasoning)) = (options.effort.as_deref(), reasoning) else {
        return;
    };
    let (enable_thinking, reasoning_effort) = match effort {
        "off" if reasoning.toggle || reasoning.accepts_off => {
            body["reasoning_budget"] = json!(0);
            let level = (reasoning.accepts_off && !reasoning.levels.is_empty()).then_some("off");
            (Some(false), level)
        }
        "on" if reasoning.toggle => (Some(true), None),
        level if reasoning.levels.iter().any(|allowed| allowed.as_str() == level) => {
            (reasoning.toggle.then_some(true), Some(level))
        }
        _ => return,
    };
    let kwargs = &mut body["chat_template_kwargs"];
    if !kwargs.is_object() {
        *kwargs = json!({});
    }
    if let Some(enabled) = enable_thinking {
        kwargs["enable_thinking"] = json!(enabled);
    }
    if let Some(level) = reasoning_effort {
        kwargs["reasoning_effort"] = json!(level);
    }
}

#[derive(Default)]
struct Parser {
    pending: Vec<u8>,
    done: bool,
}

impl Parser {
    fn push(
        &mut self,
        mut bytes: &[u8],
        mut emit: impl FnMut(Value) -> Result<(), String>,
    ) -> Result<(), String> {
        while !self.done && !bytes.is_empty() {
            let Some(newline) = bytes.iter().position(|byte| *byte == b'\n') else {
                self.pending.extend_from_slice(bytes);
                break;
            };
            self.pending.extend_from_slice(&bytes[..newline]);
            bytes = &bytes[newline + 1..];
            self.line(&mut emit)?;
        }
        Ok(())
    }

    fn line(&mut self, mut emit: impl FnMut(Value) -> Result<(), String>) -> Result<(), String> {
        let line = std::mem::take(&mut self.pending);
        let line = std::str::from_utf8(&line).map_err(|error| error.to_string())?;
        if let Some(data) = line.strip_prefix("data:") {
            match data.trim() {
                "[DONE]" => self.done = true,
                "" => {}
                json => emit(serde_json::from_str(json).map_err(|error| error.to_string())?)?,
            }
        }
        Ok(())
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Delta<'a> {
    request_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning: Option<&'a str>,
}

fn delta<'a>(request_id: &'a str, value: &'a Value) -> Delta<'a> {
    let delta = &value["choices"][0]["delta"];
    Delta {
        request_id,
        content: delta["content"].as_str().filter(|text| !text.is_empty()),
        reasoning: delta["reasoning_content"]
            .as_str()
            .filter(|text| !text.is_empty()),
    }
}

#[derive(Default)]
struct Metrics {
    chunks: u64,
    timings: Value,
    usage: Value,
}

impl Metrics {
    fn record(&mut self, value: &Value, delta: &Delta<'_>) {
        if value["timings"].is_object() {
            self.timings = value["timings"].clone();
        }
        if value["usage"].is_object() {
            self.usage = value["usage"].clone();
        }
        self.chunks += u64::from(delta.content.is_some() || delta.reasoning.is_some());
    }

    fn stats(&self, ms: u64) -> Stats {
        let (tokens, tokens_per_second) = timings(&self.timings)
            .unwrap_or_else(|| (self.chunks, rate(self.chunks, ms)));
        Stats {
            tokens,
            tokens_per_second,
            ms,
            context_tokens: context_tokens(&self.timings, &self.usage),
        }
    }
}

pub fn rate(tokens: u64, ms: u64) -> f64 {
    if ms == 0 {
        0.0
    } else {
        tokens as f64 * 1000.0 / ms as f64
    }
}

pub fn timings(timings: &Value) -> Option<(u64, f64)> {
    Some((
        timings["predicted_n"].as_u64()?,
        timings["predicted_per_second"].as_f64()?,
    ))
}

pub fn context_tokens(timings: &Value, usage: &Value) -> Option<u64> {
    if timings.is_object() {
        let cache = timings["cache_n"].as_u64().unwrap_or_default();
        let prompt = timings["prompt_n"].as_u64().unwrap_or_default();
        let predicted = timings["predicted_n"].as_u64().unwrap_or_default();
        Some(cache.saturating_add(prompt).saturating_add(predicted))
    } else {
        usage["total_tokens"].as_u64()
    }
}

pub async fn send(
    state: Arc<AppState>,
    request_id: String,
    model_id: String,
    system_prompt: String,
    history: Vec<InputMessage>,
    options: ChatOptions,
) -> Result<(), String> {
    let mut requests = state.requests.lock().await;
    if requests.contains_key(&request_id) {
        return Err("ID de generación duplicado.".into());
    }
    if history.iter().any(|message| !message.images.is_empty()) {
        let data = state.models.lock().await;
        if let Some(index) = crate::process::model_index(&data, &model_id)
            && let Err(error) = check_image_support(data.models[index].vision.active, &history)
        {
            let _ = state.app.emit("chat://done", json!({
                "requestId": request_id, "cancelled": false, "error": error, "stats": null,
            }));
            return Ok(());
        }
    }
    let (model, instance, lifetime) = state.begin_generation(&model_id).await?;
    let token = CancellationToken::new();
    requests.insert(request_id.clone(), token.clone());
    drop(requests);
    tauri::async_runtime::spawn(async move {
        let start = Instant::now();
        let mut metrics = Metrics::default();
        let (cancelled, error) = tokio::select! {
            biased;
            () = token.cancelled() => (true, None),
            () = lifetime.cancelled() => (false, Some("El modelo se apagó durante la generación.".into())),
            result = stream(&state, &model, &request_id, system_prompt, history, &options, &mut metrics) => (false, result.err()),
        };
        let stats = if error.is_none() || metrics.chunks > 0 {
            Some(metrics.stats(start.elapsed().as_millis() as u64))
        } else {
            None
        };
        state.end_generation(&model_id, instance).await;
        let mut requests = state.requests.lock().await;
        let _ = state.app.emit(
            "chat://done",
            json!({
                "requestId": request_id, "cancelled": cancelled, "error": error, "stats": stats,
            }),
        );
        requests.remove(&request_id);
    });
    Ok(())
}

async fn stream(
    state: &AppState,
    model: &ModelInfo,
    request_id: &str,
    system_prompt: String,
    history: Vec<InputMessage>,
    options: &ChatOptions,
    metrics: &mut Metrics,
) -> Result<(), String> {
    check_image_support(model.vision.active, &history)?;
    let history = {
        let _chats = state.chats.lock().await;
        let mut prepared = Vec::with_capacity(history.len());
        for message in history {
            prepared.push(input_message(&state.dir, message).await?);
        }
        prepared
    };
    let messages = messages(&system_prompt, history);
    let mut body = json!({
        "model": model.name,
        "messages": messages,
        "stream": true,
        "stream_options": {"include_usage": true},
    });
    apply_options(&mut body, options, model.reasoning.as_ref());
    let response = state
        .client
        .post(completions_url(model))
        .json(&body)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| error.to_string())?;
    let mut bytes = response.bytes_stream();
    let mut parser = Parser::default();
    let mut emit = |value: Value| {
        if let Some(error) = value.get("error") {
            return Err(error["message"]
                .as_str()
                .map_or_else(|| error.to_string(), str::to_owned));
        }
        let delta = delta(request_id, &value);
        metrics.record(&value, &delta);
        if delta.content.is_some() || delta.reasoning.is_some() {
            let _ = state.app.emit("chat://delta", delta);
        }
        Ok(())
    };
    while let Some(chunk) = bytes.next().await {
        parser.push(&chunk.map_err(|error| error.to_string())?, &mut emit)?;
        if parser.done {
            return Ok(());
        }
    }
    parser.line(emit)?;
    if parser.done {
        Ok(())
    } else {
        Err("La generación terminó antes de recibir [DONE].".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attachments::tests::{GIF_BASE64, TempChats};

    #[tokio::test]
    async fn builds_openai_content_from_saved_images() {
        let app = TempChats::new();
        let saved = attachments::save(&app.0, "test-chat", GIF_BASE64, "image/gif")
            .await
            .unwrap();
        let message = serde_json::from_value(json!({
            "role": "user", "content": "Describe la imagen", "images": [saved.path],
        }))
        .unwrap();
        assert_eq!(
            input_message(&app.0, message).await.unwrap(),
            json!({
                "role": "user",
                "content": [
                    {"type": "text", "text": "Describe la imagen"},
                    {"type": "image_url", "image_url": {"url": format!("data:image/gif;base64,{GIF_BASE64}")}},
                ]
            })
        );
        let plain = json!({"role": "assistant", "content": "Texto"});
        let message = serde_json::from_value(plain.clone()).unwrap();
        assert_eq!(input_message(&app.0, message).await.unwrap(), plain);
    }

    #[test]
    fn refuses_images_without_active_vision() {
        let plain = InputMessage {
            role: Role::User,
            content: String::new(),
            images: vec![],
        };
        assert!(check_image_support(false, &[plain]).is_ok());
        let with_image = [InputMessage {
            role: Role::User,
            content: String::new(),
            images: vec!["image.png".into()],
        }];
        assert_eq!(
            check_image_support(false, &with_image),
            Err("Este modelo no tiene la visión activada.")
        );
        assert!(check_image_support(true, &with_image).is_ok());
    }

    #[test]
    fn preserves_attachments_in_saved_messages() {
        let mut stored = json!({
            "id": "message",
            "role": "user",
            "content": "Hola",
            "createdAt": 1,
        });
        let old: Message = serde_json::from_value(stored.clone()).unwrap();
        assert!(old.attachments.is_none());
        stored["attachments"] = json!([{
            "id": "attachment",
            "kind": "text",
            "name": "note.txt",
            "mime": "text/plain",
            "sizeBytes": 4,
            "text": "Hola",
        }]);
        let message: Message = serde_json::from_value(stored.clone()).unwrap();
        assert_eq!(serde_json::to_value(message).unwrap(), stored);
    }

    fn reasoning(accepts_off: bool) -> ReasoningInfo {
        ReasoningInfo {
            toggle: true,
            levels: vec!["low".into(), "high".into(), "xhigh".into()],
            default: Some("high".into()),
            accepts_off,
        }
    }

    #[test]
    fn null_and_unsupported_effort_preserve_body() {
        let original = json!({"stream": true, "chat_template_kwargs": {"other": 1}});
        for effort in [None, Some("medium")] {
            let mut body = original.clone();
            let options = ChatOptions {
                effort: effort.map(str::to_owned),
                ..ChatOptions::default()
            };
            apply_options(&mut body, &options, Some(&reasoning(true)));
            assert_eq!(body, original);
        }
        let mut body = original.clone();
        let options = ChatOptions {
            effort: Some("off".into()),
            ..ChatOptions::default()
        };
        apply_options(&mut body, &options, None);
        assert_eq!(body, original);
    }

    #[test]
    fn off_disables_thinking_and_sends_effort_only_if_accepted() {
        let options = ChatOptions {
            effort: Some("off".into()),
            ..ChatOptions::default()
        };
        for (accepts_off, expected_kwargs) in [
            (true, json!({"enable_thinking": false, "reasoning_effort": "off"})),
            (false, json!({"enable_thinking": false})),
        ] {
            let mut body = json!({});
            apply_options(&mut body, &options, Some(&reasoning(accepts_off)));
            assert_eq!(
                body,
                json!({
                    "chat_template_kwargs": expected_kwargs,
                    "reasoning_budget": 0
                })
            );
        }
    }

    #[test]
    fn on_and_high_enable_thinking_and_merge_template_kwargs() {
        for (effort, expected_kwargs) in [
            ("on", json!({"other": 1, "enable_thinking": true})),
            ("high", json!({"other": 1, "enable_thinking": true, "reasoning_effort": "high"})),
        ] {
            let options = ChatOptions {
                effort: Some(effort.into()),
                ..ChatOptions::default()
            };
            let mut body = json!({"chat_template_kwargs": {"other": 1}});
            apply_options(&mut body, &options, Some(&reasoning(true)));
            assert_eq!(body, json!({"chat_template_kwargs": expected_kwargs}));
        }
    }

    #[test]
    fn temperature_and_max_tokens_apply_without_reasoning() {
        let options = serde_json::from_value(json!({
            "effort": null, "temperature": 0.65, "maxTokens": 256
        }))
        .unwrap();
        let mut body = json!({"stream": false});
        apply_options(&mut body, &options, None);
        assert_eq!(
            body,
            json!({"stream": false, "temperature": 0.65, "max_tokens": 256})
        );
    }

    #[test]
    fn migrates_old_chat_with_thinking_disabled() {
        let mut chat: Chat = serde_json::from_value(json!({
            "id": "chat", "title": "", "pinned": false, "createdAt": 0,
            "updatedAt": 0, "systemPrompt": "", "messages": [], "thinking": false
        }))
        .unwrap();
        chat.migrate_thinking();
        assert_eq!(chat.effort.as_deref(), Some("off"));
        let saved = serde_json::to_value(chat).unwrap();
        assert_eq!(saved["effort"], "off");
        assert!(saved.get("thinking").is_none());
    }

    #[test]
    fn parses_split_chunks_reasoning_timings_and_done() {
        let mut parser = Parser::default();
        let mut output = Vec::new();
        let mut metrics = Metrics::default();
        let mut emit = |value: Value| {
            let delta = delta("req", &value);
            metrics.record(&value, &delta);
            output.push((
                delta.content.map(str::to_owned),
                delta.reasoning.map(str::to_owned),
            ));
            Ok(())
        };
        let sse = concat!(
            ": heartbeat\r\n\r\n",
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"sí\"}}]}\r\n\n",
            "data:{\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n",
            "data: {\"timings\":{\"cache_n\":20,\"prompt_n\":3,\"predicted_n\":9,\"predicted_per_second\":4.5}}\n",
            "data: {\"choices\":[],\"usage\":{\"total_tokens\":12}}\n",
            "data: [DONE]\n",
            "data: bad\n",
        );
        for byte in sse.as_bytes() {
            parser.push(std::slice::from_ref(byte), &mut emit).unwrap();
        }
        assert!(parser.done);
        assert_eq!(
            output,
            vec![
                (None, Some("sí".into())),
                (Some("ok".into()), None),
                (None, None),
                (None, None)
            ]
        );
        assert_eq!(metrics.chunks, 2);
        let stats = metrics.stats(2_000);
        assert_eq!(
            (stats.tokens, stats.tokens_per_second, stats.ms),
            (9, 4.5, 2_000)
        );
        assert_eq!(stats.context_tokens, Some(32));
    }

    #[test]
    fn missing_timing_counts_default_to_zero() {
        let usage = json!({"total_tokens": 23});
        assert_eq!(context_tokens(&json!({"prompt_n": 5}), &usage), Some(5));
        assert_eq!(context_tokens(&json!({}), &usage), Some(0));
    }

    #[test]
    fn uses_latest_usage_total_without_timings() {
        let mut metrics = Metrics::default();
        for value in [
            json!({"usage": {"total_tokens": 8}}),
            json!({"usage": {"total_tokens": 12}}),
            json!({"usage": null}),
        ] {
            metrics.record(&value, &delta("request", &value));
        }
        let stats = serde_json::to_value(metrics.stats(1000)).unwrap();
        assert_eq!(stats["contextTokens"].as_u64(), Some(12));
    }

    #[test]
    fn counts_output_chunks_without_timings() {
        let mut metrics = Metrics::default();
        for value in [
            json!({"choices":[{"delta":{"role":"assistant"}}]}),
            json!({"choices":[{"delta":{"content":"hi"}}]}),
            json!({"choices":[{"delta":{"reasoning_content":"think"}}]}),
            json!({"choices":[{"delta":{}}]}),
        ] {
            metrics.record(&value, &delta("request", &value));
        }
        let stats = metrics.stats(1000);
        assert_eq!(stats.tokens_per_second, 2.0);
        assert_eq!(stats.context_tokens, None);
        assert!(serde_json::to_value(stats).unwrap().get("contextTokens").is_none());
    }
}
