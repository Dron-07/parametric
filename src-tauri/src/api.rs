use crate::{
    delegations::{self, Delegation},
    models::ModelInfo,
    process::{self, ModelError},
    state::AppState,
};
use axum::{
    Json, Router,
    extract::{Path, Query, Request, State, rejection::JsonRejection},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{net::Ipv4Addr, sync::Arc};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

pub struct ApiError(StatusCode, String);

impl ApiError {
    pub fn internal(error: String) -> Self {
        Self(StatusCode::INTERNAL_SERVER_ERROR, error)
    }
    pub fn not_found(error: &str) -> Self {
        Self(StatusCode::NOT_FOUND, error.into())
    }
    pub fn no_online() -> Self {
        Self(
            StatusCode::CONFLICT,
            "No hay ningún modelo encendido. Enciende uno en parametric o indica 'model'.".into(),
        )
    }
}

impl From<ModelError> for ApiError {
    fn from(error: ModelError) -> Self {
        match error {
            ModelError::Unknown => Self::not_found(&error.message()),
            ModelError::Operation(message) => Self(StatusCode::CONFLICT, message),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

pub async fn bind(port: u16) -> Result<TcpListener, String> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .await
        .map_err(|error| format!("API HTTP local (puerto {port}): {error}"))
}

pub fn serve(listener: TcpListener, state: Arc<AppState>, shutdown: CancellationToken) {
    let routes = Router::new()
        .route("/api/models", get(models))
        .route("/api/models/{id}/start", post(start))
        .route("/api/models/{id}/stop", post(stop))
        .route("/api/delegate", post(delegate))
        .route("/api/delegations", get(list))
        .route("/api/delegations/{id}", get(get_delegation))
        .fallback(|| async { ApiError::not_found("Ruta desconocida.") })
        .layer(middleware::from_fn_with_state(state.clone(), authenticate))
        .route("/api/health", get(health))
        .with_state(state);
    tauri::async_runtime::spawn(async move {
        if let Err(error) = axum::serve(listener, routes)
            .with_graceful_shutdown(shutdown.cancelled_owned())
            .await
        {
            eprintln!("API HTTP local: {error}");
        }
    });
}

async fn authenticate(
    State(state): State<Arc<AppState>>,
    request: Request,
    next: Next,
) -> Response {
    let valid = {
        let api = state.api.read().await;
        request
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|header| header.to_str().ok())
            .and_then(|header| header.strip_prefix("Bearer "))
            .is_some_and(|token| token == api.token)
    };
    if valid {
        next.run(request).await
    } else {
        ApiError(StatusCode::UNAUTHORIZED, "Token inválido o ausente.".into()).into_response()
    }
}

async fn health() -> Json<Value> {
    Json(json!({"ok": true, "app": "myai", "version": env!("CARGO_PKG_VERSION")}))
}

async fn models(State(state): State<Arc<AppState>>) -> Json<Vec<ModelInfo>> {
    Json(state.models.lock().await.models.clone())
}

async fn start(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<ModelInfo>, ApiError> {
    let model = process::start(&state, &id).await?;
    if model.status == crate::models::ModelStatus::Loading {
        return Ok(Json(process::wait_ready(&state, &id).await?));
    }
    Ok(Json(model))
}

async fn stop(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<ModelInfo>, ApiError> {
    Ok(Json(process::stop(&state, &id).await?))
}

async fn delegate(
    State(state): State<Arc<AppState>>,
    request: Result<Json<delegations::Request>, JsonRejection>,
) -> Result<Json<Delegation>, ApiError> {
    let Json(request) = request.map_err(|error| ApiError(error.status(), error.body_text()))?;
    Ok(Json(delegations::delegate(state, request).await?))
}

#[derive(Deserialize)]
struct Limit {
    limit: Option<usize>,
}

async fn list(
    State(state): State<Arc<AppState>>,
    Query(query): Query<Limit>,
) -> Json<Vec<Delegation>> {
    Json(delegations::list(&state, query.limit.unwrap_or(50)).await)
}

async fn get_delegation(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Delegation>, ApiError> {
    state
        .delegations
        .lock()
        .await
        .iter()
        .find(|item| item.id == id)
        .cloned()
        .map(Json)
        .ok_or_else(|| ApiError::not_found("Delegación desconocida."))
}
