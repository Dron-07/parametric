use crate::{
    api,
    attachments::{self, SavedAttachment},
    chat::{self, Chat, ChatMeta, ChatOptions, InputMessage},
    delegations::{self, Delegation},
    models::{self, ModelConfig, ModelInfo},
    process,
    state::AppState,
    storage::{self, ApiFile, Settings},
};
use serde::Serialize;
use std::{io::ErrorKind, path::Path, sync::Arc};
use tauri::State;
use tokio::fs;
use tokio_util::sync::CancellationToken;

#[tauri::command]
pub async fn list_models(state: State<'_, Arc<AppState>>) -> Result<Vec<ModelInfo>, String> {
    Ok(state.models.lock().await.models.clone())
}

#[tauri::command]
pub async fn rescan_models(state: State<'_, Arc<AppState>>) -> Result<Vec<ModelInfo>, String> {
    let _preferences = state.preferences.lock().await;
    let dirs = state.settings.read().await.model_dirs.clone();
    state.rescan(dirs).await
}

#[tauri::command]
pub async fn start_model(state: State<'_, Arc<AppState>>, id: String) -> Result<ModelInfo, String> {
    process::start(state.inner(), &id)
        .await
        .map_err(process::ModelError::message)
}

#[tauri::command]
pub async fn stop_model(state: State<'_, Arc<AppState>>, id: String) -> Result<ModelInfo, String> {
    process::stop(&state, &id)
        .await
        .map_err(process::ModelError::message)
}

#[tauri::command]
pub async fn update_model_config(
    state: State<'_, Arc<AppState>>,
    id: String,
    config: ModelConfig,
) -> Result<ModelInfo, String> {
    let _lifecycle = state.model_lifecycle.lock().await;
    let mut data = state.models.lock().await;
    let index = process::model_index(&data, &id).ok_or("Modelo desconocido.")?;
    state.save_model_config(&mut data, index, config).await
}

#[tauri::command]
pub async fn set_model_ctx(
    state: State<'_, Arc<AppState>>,
    id: String,
    ctx: Option<u32>,
) -> Result<ModelInfo, String> {
    process::set_model_ctx(state.inner(), &id, ctx).await
}

#[tauri::command]
pub async fn set_model_vision(
    state: State<'_, Arc<AppState>>,
    id: String,
    enabled: bool,
) -> Result<ModelInfo, String> {
    process::set_model_vision(state.inner(), &id, enabled).await
}

#[tauri::command]
pub async fn get_model_log(state: State<'_, Arc<AppState>>, id: String) -> Result<String, String> {
    process::get_log(&state, &id)
        .await
        .map_err(process::ModelError::message)
}

#[tauri::command]
pub async fn get_settings(state: State<'_, Arc<AppState>>) -> Result<Settings, String> {
    Ok(state.settings.read().await.clone())
}

#[tauri::command]
pub async fn save_settings(
    state: State<'_, Arc<AppState>>,
    mut settings: Settings,
) -> Result<Settings, String> {
    let _preferences = state.preferences.lock().await;
    let current = state.settings.read().await.clone();
    if settings.api_port != current.api_port {
        let listener = api::bind(settings.api_port).await?;
        settings.api_port = listener
            .local_addr()
            .map_err(|error| error.to_string())?
            .port();
        let mut api_file = state.api.write().await;
        let updated = ApiFile {
            port: settings.api_port,
            token: api_file.token.clone(),
        };
        let settings_path = state.dir.join("settings.json");
        storage::write(&settings_path, &settings).await?;
        if let Err(error) = storage::write_api(&state.dir, &updated).await {
            return match storage::write(&settings_path, &current).await {
                Ok(()) => Err(error),
                Err(rollback) => Err(format!(
                    "{error}. No se pudo restaurar settings.json: {rollback}"
                )),
            };
        }
        let mut shutdown = state.api_shutdown.lock().await;
        shutdown.cancel();
        *shutdown = CancellationToken::new();
        api::serve(listener, state.inner().clone(), shutdown.clone());
        *api_file = updated;
    } else {
        storage::write(&state.dir.join("settings.json"), &settings).await?;
    }
    *state.settings.write().await = settings.clone();
    state.rescan(settings.model_dirs.clone()).await?;
    Ok(settings)
}

#[tauri::command]
pub async fn detect_llama_server() -> Result<Option<String>, String> {
    Ok(process::detect_llama_server().await)
}

#[tauri::command]
pub async fn list_chats(state: State<'_, Arc<AppState>>) -> Result<Vec<ChatMeta>, String> {
    let _chats = state.chats.lock().await;
    let mut entries = fs::read_dir(state.dir.join("chats"))
        .await
        .map_err(|error| error.to_string())?;
    let mut chats = Vec::<ChatMeta>::new();
    while let Some(entry) = entries
        .next_entry()
        .await
        .map_err(|error| error.to_string())?
    {
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "json")
            && let Some(chat) = storage::read(&path).await?
        {
            chats.push(chat);
        }
    }
    chats.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(a.id.cmp(&b.id)));
    Ok(chats)
}

#[tauri::command]
pub async fn get_chat(state: State<'_, Arc<AppState>>, id: String) -> Result<Chat, String> {
    state.read_chat(&id).await
}

#[tauri::command]
pub async fn save_chat(
    state: State<'_, Arc<AppState>>,
    mut chat: Chat,
) -> Result<ChatMeta, String> {
    let _chats = state.chats.lock().await;
    let path = state.chat_path(&chat.meta.id)?;
    chat.migrate_thinking();
    chat.meta.updated_at = storage::now();
    storage::write(&path, &chat).await?;
    Ok(chat.meta)
}

#[tauri::command]
pub async fn delete_chat(state: State<'_, Arc<AppState>>, id: String) -> Result<(), String> {
    let _chats = state.chats.lock().await;
    let path = state.chat_path(&id)?;
    attachments::delete(&state.dir, &id).await?;
    match fs::remove_file(path).await {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

#[tauri::command]
pub async fn save_attachment(
    state: State<'_, Arc<AppState>>,
    chat_id: String,
    name: String,
    data_base64: String,
    mime: String,
) -> Result<SavedAttachment, String> {
    let _chats = state.chats.lock().await;
    state.chat_path(&chat_id)?;
    // The client keeps the original name. On disk, only the generated UUID is used.
    drop(name);
    attachments::save(&state.dir, &chat_id, &data_base64, &mime).await
}

#[tauri::command]
pub async fn read_attachment(
    state: State<'_, Arc<AppState>>,
    path: String,
) -> Result<String, String> {
    let _chats = state.chats.lock().await;
    attachments::data_url(&state.dir, Path::new(&path)).await
}

#[tauri::command]
pub async fn send_message(
    state: State<'_, Arc<AppState>>,
    request_id: String,
    model_id: String,
    system_prompt: String,
    messages: Vec<InputMessage>,
    options: ChatOptions,
) -> Result<(), String> {
    chat::send(
        state.inner().clone(),
        request_id,
        model_id,
        system_prompt,
        messages,
        options,
    )
    .await
}

#[tauri::command]
pub async fn cancel_generation(
    state: State<'_, Arc<AppState>>,
    request_id: String,
) -> Result<(), String> {
    if let Some(token) = state.requests.lock().await.get(&request_id) {
        token.cancel();
    }
    Ok(())
}

#[tauri::command]
pub async fn list_delegations(
    state: State<'_, Arc<AppState>>,
    limit: Option<usize>,
) -> Result<Vec<Delegation>, String> {
    Ok(delegations::list(&state, limit.unwrap_or(200)).await)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiInfo {
    port: u16,
    token: String,
    mcp_command: String,
}

async fn api_info(api: ApiFile) -> ApiInfo {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let path = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../mcp-server/dist/index.js"
    ));
    let absolute = match fs::canonicalize(path).await {
        Ok(path) => path,
        // The MCP build may not exist yet. Give the path where it will be generated.
        Err(_) => {
            let root = manifest.parent().unwrap_or(manifest);
            fs::canonicalize(root)
                .await
                .unwrap_or_else(|_| root.into())
                .join("mcp-server")
                .join("dist")
                .join("index.js")
        }
    };
    ApiInfo {
        port: api.port,
        token: api.token,
        mcp_command: format!(
            "claude mcp add myai -- node \"{}\"",
            models::display_path(&absolute)
        ),
    }
}

#[tauri::command]
pub async fn get_api_info(state: State<'_, Arc<AppState>>) -> Result<ApiInfo, String> {
    let api = state.api.read().await.clone();
    Ok(api_info(api).await)
}

#[tauri::command]
pub async fn regenerate_api_token(state: State<'_, Arc<AppState>>) -> Result<ApiInfo, String> {
    let updated = {
        let mut api = state.api.write().await;
        let updated = ApiFile {
            port: api.port,
            token: storage::new_token(),
        };
        storage::write_api(&state.dir, &updated).await?;
        *api = updated.clone();
        updated
    };
    Ok(api_info(updated).await)
}
