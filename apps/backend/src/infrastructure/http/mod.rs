pub mod error;

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use axum::{Json, Router};
use serde::Serialize;
use tower_http::services::{ServeDir, ServeFile};

use crate::application::health::{CheckHealth, HealthCheckError};
use crate::domain::HealthStatus;
use crate::infrastructure::http::error::ApiErrorResponse;

#[derive(Clone)]
struct AppState {
    check_health: Arc<CheckHealth>,
}

#[derive(Debug, Serialize)]
struct HealthResponseDto {
    status: &'static str,
}

pub fn build_router(check_health: Arc<CheckHealth>, static_dir: PathBuf) -> Router {
    let state = AppState { check_health };
    let index_html = static_dir.join("index.html");

    let api_router = Router::new()
        .route("/health", get(health_handler))
        .fallback(api_not_found);

    Router::new()
        .nest("/api", api_router)
        .route("/api", any(api_not_found))
        .route_service("/create", ServeFile::new(&index_html))
        .route_service("/create/", ServeFile::new(&index_html))
        .route_service("/c/{share_link}", ServeFile::new(&index_html))
        .route_service("/c/{share_link}/", ServeFile::new(&index_html))
        .fallback_service(ServeDir::new(&static_dir))
        .with_state(state)
}

async fn api_not_found() -> Response {
    ApiErrorResponse::not_found("API endpoint not found").into_response()
}

async fn health_handler(State(state): State<AppState>) -> Response {
    match state.check_health.execute().await {
        Ok(HealthStatus::Ok) => {
            (StatusCode::OK, Json(HealthResponseDto { status: "ok" })).into_response()
        }
        Err(HealthCheckError::Unavailable(reason)) => {
            tracing::error!(error = %reason, "database health check failed");
            ApiErrorResponse::service_unavailable("Database is unavailable").into_response()
        }
    }
}
