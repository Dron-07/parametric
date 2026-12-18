mod api;
mod attachments;
mod chat;
mod commands;
mod delegations;
mod gguf;
mod launchers;
mod models;
mod process;
mod state;
mod storage;

use state::AppState;
use std::sync::Arc;
use tauri::{Manager, RunEvent, WindowEvent};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            let (state, listener) =
                tauri::async_runtime::block_on(AppState::load(app.handle().clone(), dir))
                    .map_err(std::io::Error::other)?;
            let shutdown =
                tauri::async_runtime::block_on(async { state.api_shutdown.lock().await.clone() });
            app.manage(state.clone());
            tauri::async_runtime::spawn(process::watch_external(state.clone()));
            api::serve(listener, state, shutdown);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_models,
            commands::rescan_models,
            commands::start_model,
            commands::stop_model,
            commands::update_model_config,
            commands::set_model_ctx,
            commands::set_model_vision,
            commands::get_model_log,
            commands::get_settings,
            commands::save_settings,
            commands::detect_llama_server,
            commands::list_chats,
            commands::get_chat,
            commands::save_chat,
            commands::delete_chat,
            commands::save_attachment,
            commands::read_attachment,
            commands::send_message,
            commands::cancel_generation,
            commands::list_delegations,
            commands::get_api_info,
            commands::regenerate_api_token,
        ])
        .build(tauri::generate_context!())
        .expect("error while building myai");

    app.run(|app, event| {
        if matches!(
            event,
            RunEvent::Exit
                | RunEvent::WindowEvent {
                    event: WindowEvent::CloseRequested { .. },
                    ..
                }
        ) {
            let state = app.state::<Arc<AppState>>();
            tauri::async_runtime::block_on(state.shutdown());
        }
    });
}
