use crate::{
    api::ApiError,
    chat::{self, ChatOptions},
    models::{ModelInfo, ModelStatus},
    process,
    state::AppState,
    storage,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{sync::Arc, time::Duration};
use tauri::Emitter;
use tokio::time::{self, Instant};

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DelegationStatus {
    Queued,
    Running,
    Done,
    Failed,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    Claude,
    App,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Delegation {
    pub id: String,
    pub title: String,
    pub prompt: String,
    pub system: Option<String>,
    pub model_id: String,
    pub model_name: String,
    pub status: DelegationStatus,
    pub source: Source,
    pub created_at: u64,
    pub started_at: Option<u64>,
    pub finished_at: Option<u64>,
    pub output: Option<String>,
    pub error: Option<String>,
    pub tokens: Option<u64>,
    pub tokens_per_second: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    title: String,
    prompt: String,
    system: Option<String>,
    model: Option<String>,
    start_if_off: Option<bool>,
    #[serde(flatten)]
    options: ChatOptions,
    #[serde(default)]
    thinking: Option<bool>,
}

#[derive(Debug, PartialEq, Eq)]
enum SelectionError {
    Unknown,
    NoOnline,
}

fn select<'a>(
    models: &'a [ModelInfo],
    requested: Option<&str>,
    start_if_off: bool,
) -> Result<&'a ModelInfo, SelectionError> {
    if let Some(requested) = requested {
        let query = requested.to_lowercase();
        let model = models
            .iter()
            .find(|model| model.id == requested)
            .or_else(|| {
                models
                    .iter()
                    .find(|model| model.name.to_lowercase().contains(&query))
            })
            .ok_or(SelectionError::Unknown)?;
        if model.status == ModelStatus::On || start_if_off {
            return Ok(model);
        }
        return Err(SelectionError::NoOnline);
    }

    models
        .iter()
        .find(|model| model.status == ModelStatus::On && !model.busy)
        .or_else(|| models.iter().find(|model| model.status == ModelStatus::On))
        .ok_or(SelectionError::NoOnline)
}

pub async fn list(state: &AppState, limit: usize) -> Vec<Delegation> {
    state
        .delegations
        .lock()
        .await
        .iter()
        .take(limit)
        .cloned()
        .collect()
}

async fn publish(state: &AppState, delegation: &Delegation) -> Result<(), String> {
    let mut entries = state.delegations.lock().await;
    let mut updated = entries.clone();
    if let Some(existing) = updated.iter_mut().find(|item| item.id == delegation.id) {
        *existing = delegation.clone();
    } else {
        let index = updated.partition_point(|item| item.created_at > delegation.created_at);
        updated.insert(index, delegation.clone());
    }
    updated.truncate(500);
    storage::write(&state.dir.join("delegations.json"), &updated).await?;
    *entries = updated;
    let _ = state.app.emit("delegations://changed", delegation);
    Ok(())
}

pub async fn delegate(state: Arc<AppState>, request: Request) -> Result<Delegation, ApiError> {
    let start_if_off = request.model.is_some() && request.start_if_off.unwrap_or(true);
    let model = {
        let data = state.models.lock().await;
        select(&data.models, request.model.as_deref(), start_if_off).cloned()
    }
    .map_err(|error| match error {
        SelectionError::Unknown => ApiError::not_found("Modelo desconocido."),
        SelectionError::NoOnline => ApiError::no_online(),
    })?;

    let delegation = Delegation {
        id: uuid::Uuid::new_v4().to_string(),
        title: request.title,
        prompt: request.prompt,
        system: request.system,
        model_id: model.id,
        model_name: model.name,
        status: DelegationStatus::Queued,
        source: Source::Claude,
        created_at: storage::now(),
        started_at: None,
        finished_at: None,
        output: None,
        error: None,
        tokens: None,
        tokens_per_second: None,
        context_tokens: None,
    };

    let task = tauri::async_runtime::spawn(async move {
        let deadline = Instant::now() + Duration::from_secs(900);
        publish(&state, &delegation).await?;
        execute(
            state,
            delegation,
            start_if_off,
            request.options,
            request.thinking,
            deadline,
        )
        .await
    });
    task.await
        .map_err(|error| ApiError::internal(error.to_string()))?
        .map_err(ApiError::internal)
}

async fn execute(
    state: Arc<AppState>,
    mut delegation: Delegation,
    start_if_off: bool,
    mut options: ChatOptions,
    thinking: Option<bool>,
    deadline: Instant,
) -> Result<Delegation, String> {
    delegation.status = DelegationStatus::Running;
    delegation.started_at = Some(storage::now());
    publish(&state, &delegation).await?;

    let id = &delegation.model_id;
    let ready = async {
        if start_if_off {
            process::start(&state, id)
                .await
                .map_err(process::ModelError::message)?;
            let info = process::wait_ready(&state, id)
                .await
                .map_err(process::ModelError::message)?;
            if info.status != ModelStatus::On {
                return Err(info
                    .error
                    .unwrap_or_else(|| "El modelo no está encendido.".into()));
            }
        }
        state.begin_generation(id).await
    };
    let result = match time::timeout_at(deadline, ready).await {
        Ok(Ok((model, instance, lifetime))) => {
            if options.effort.is_none() {
                options.effort = thinking.map(|enabled| {
                    if enabled {
                        model
                            .reasoning
                            .as_ref()
                            .and_then(|reasoning| reasoning.default.clone())
                            .unwrap_or_else(|| "on".into())
                    } else {
                        "off".into()
                    }
                });
            }
            let result = tokio::select! {
                biased;
                () = lifetime.cancelled() => Err("El modelo se apagó durante la generación.".into()),
                () = time::sleep_until(deadline) => Err(timeout_message()),
                result = complete(&state, &model, &delegation, &options) => result,
            };
            state.end_generation(id, instance).await;
            result
        }
        Ok(Err(error)) => Err(error),
        Err(_) => Err(timeout_message()),
    };
    delegation.finished_at = Some(storage::now());
    match result {
        Ok((output, tokens, tokens_per_second, context_tokens)) => {
            delegation.status = DelegationStatus::Done;
            delegation.output = Some(output);
            delegation.tokens = tokens;
            delegation.tokens_per_second = tokens_per_second;
            delegation.context_tokens = context_tokens;
        }
        Err(error) => {
            delegation.status = DelegationStatus::Failed;
            delegation.error = Some(error);
        }
    }
    publish(&state, &delegation).await?;
    Ok(delegation)
}

fn timeout_message() -> String {
    "La delegación superó los 15 minutos.".into()
}

async fn complete(
    state: &AppState,
    model: &ModelInfo,
    delegation: &Delegation,
    options: &ChatOptions,
) -> Result<(String, Option<u64>, Option<f64>, Option<u64>), String> {
    let messages = chat::messages(
        delegation.system.as_deref().unwrap_or_default(),
        [json!({"role": "user", "content": delegation.prompt})],
    );
    let mut body = json!({"model": model.name, "messages": messages, "stream": false});
    chat::apply_options(&mut body, options, model.reasoning.as_ref());
    let started = Instant::now();
    let result: serde_json::Value = state
        .client
        .post(chat::completions_url(model))
        .json(&body)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| error.to_string())?
        .json()
        .await
        .map_err(|error| error.to_string())?;
    let choice = &result["choices"][0];
    let output = choice["message"]["content"].as_str().unwrap_or("");
    if output.trim().is_empty() {
        // Los modelos que razonan pueden gastar todo max_tokens en reasoning_content.
        let reasoned = choice["message"]["reasoning_content"]
            .as_str()
            .is_some_and(|text| !text.trim().is_empty());
        return Err(if choice["finish_reason"] == "length" && reasoned {
            "El modelo gastó todos los tokens razonando y no llegó a responder. Sube max_tokens o quítalo.".into()
        } else {
            "Respuesta del modelo sin contenido.".into()
        });
    }
    let (tokens, rate) = if let Some((tokens, rate)) = chat::timings(&result["timings"]) {
        (Some(tokens), Some(rate))
    } else {
        let tokens = result["usage"]["completion_tokens"].as_u64();
        (
            tokens,
            tokens.map(|tokens| chat::rate(tokens, started.elapsed().as_millis() as u64)),
        )
    };
    let context_tokens = chat::context_tokens(&result["timings"], &result["usage"]);
    Ok((output.into(), tokens, rate, context_tokens))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_effort_and_legacy_thinking_in_delegate_body() {
        let request: Request = serde_json::from_value(json!({
            "title": "Task", "prompt": "Prompt", "effort": "high", "thinking": false,
            "temperature": 0.7, "maxTokens": 256
        }))
        .unwrap();
        assert_eq!(request.options.effort.as_deref(), Some("high"));
        assert_eq!(request.options.temperature, Some(0.7));
        assert_eq!(request.options.max_tokens, Some(256));
        assert_eq!(request.thinking, Some(false));
    }

    fn model(id: &str, name: &str, status: ModelStatus, busy: bool) -> ModelInfo {
        ModelInfo {
            id: id.into(),
            name: name.into(),
            path: String::new(),
            size_bytes: 0,
            parts: 1,
            folder: String::new(),
            status,
            busy,
            port: None,
            ctx_size: None,
            max_ctx: None,
            script_ctx: None,
            kv_bytes_per_token: None,
            error: None,
            config: Default::default(),
            reasoning: None,
            vision: Default::default(),
            launcher: None,
            external: false,
        }
    }

    #[test]
    fn exact_id_precedes_case_insensitive_name_and_off_needs_permission() {
        let models = [
            model("first", "contains target", ModelStatus::On, false),
            model("target", "Other Model", ModelStatus::Off, false),
        ];
        assert_eq!(select(&models, Some("target"), true).unwrap().id, "target");
        assert_eq!(
            select(&models, Some("CONTAINS"), false).unwrap().id,
            "first"
        );
        assert_eq!(
            select(&models, Some("target"), false).unwrap_err(),
            SelectionError::NoOnline
        );
        assert_eq!(
            select(&models, Some("absent"), true).unwrap_err(),
            SelectionError::Unknown
        );
    }

    #[test]
    fn prefers_idle_then_busy_and_never_implicitly_starts_a_model() {
        let models = [
            model("off", "Alpha", ModelStatus::Off, false),
            model("busy", "Beta", ModelStatus::On, true),
            model("idle", "Gamma", ModelStatus::On, false),
        ];
        assert_eq!(select(&models, None, true).unwrap().id, "idle");
        assert_eq!(select(&models[..2], None, true).unwrap().id, "busy");
        assert_eq!(
            select(&models[..1], None, true).unwrap_err(),
            SelectionError::NoOnline
        );
    }
}
