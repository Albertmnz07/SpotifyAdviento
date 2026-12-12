use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

use spotify_adviento::application::health::{CheckHealth, HealthCheckError, HealthCheckPort};
use spotify_adviento::infrastructure::http::build_router;

struct FakeHealthCheck {
    healthy: bool,
}

impl HealthCheckPort for FakeHealthCheck {
    fn check_database(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<(), HealthCheckError>> + Send + '_>,
    > {
        let healthy = self.healthy;
        Box::pin(async move {
            if healthy {
                Ok(())
            } else {
                Err(HealthCheckError::Unavailable(
                    "database unreachable".to_string(),
                ))
            }
        })
    }
}

fn validate_against_definition(definition_name: &str, instance: &Value) {
    let schema_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("contracts")
        .join("api.schema.json");
    let raw_schema = std::fs::read_to_string(&schema_path)
        .unwrap_or_else(|err| panic!("failed to read {}: {err}", schema_path.display()));
    let root_schema: Value = serde_json::from_str(&raw_schema)
        .expect("apps/contracts/api.schema.json must be valid JSON");

    let wrapper = serde_json::json!({
        "$schema": "http://json-schema.org/draft-07/schema#",
        "$ref": format!("urn:spotify-advent:api#/definitions/{definition_name}"),
    });

    let registry = jsonschema::Registry::new()
        .add(
            "urn:spotify-advent:api",
            jsonschema::Resource::from_contents(root_schema),
        )
        .expect("failed to register api.schema.json resource")
        .prepare()
        .expect("failed to prepare JSON Schema registry");

    let validator = jsonschema::options()
        .with_draft(jsonschema::Draft::Draft7)
        .with_registry(&registry)
        .should_validate_formats(true)
        .build(&wrapper)
        .expect("failed to build Draft-07 validator");

    let errors: Vec<String> = validator
        .iter_errors(instance)
        .map(|err| err.to_string())
        .collect();

    assert!(
        errors.is_empty(),
        "JSON payload failed validation against #/definitions/{definition_name}:\nPayload: {instance}\nErrors: {errors:#?}"
    );
}

#[tokio::test]
async fn get_api_health_returns_200_matching_health_response_schema_when_db_is_healthy() {
    let check_health = Arc::new(CheckHealth::new(Arc::new(FakeHealthCheck {
        healthy: true,
    })));
    let static_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("frontend")
        .join("dist");
    let app = build_router(check_health, static_dir);

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(
        content_type.starts_with("application/json"),
        "expected application/json Content-Type, got: {content_type}"
    );

    let body_bytes = response.into_body().collect().await.unwrap().to_bytes();
    let payload: Value = serde_json::from_slice(&body_bytes).expect("response must be valid JSON");
    validate_against_definition("HealthResponse", &payload);
    assert_eq!(payload["status"], "ok");
}

#[tokio::test]
async fn get_api_health_returns_503_service_unavailable_matching_api_error_schema_when_db_fails() {
    let check_health = Arc::new(CheckHealth::new(Arc::new(FakeHealthCheck {
        healthy: false,
    })));
    let static_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("frontend")
        .join("dist");
    let app = build_router(check_health, static_dir);

    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(
        content_type.starts_with("application/json"),
        "expected application/json Content-Type, got: {content_type}"
    );

    let body_bytes = response.into_body().collect().await.unwrap().to_bytes();
    let payload: Value = serde_json::from_slice(&body_bytes).expect("response must be valid JSON");
    validate_against_definition("ApiError", &payload);
    assert_eq!(payload["code"], "SERVICE_UNAVAILABLE");
}

#[tokio::test]
async fn unmatched_api_routes_return_404_json_api_error_never_html() {
    let check_health = Arc::new(CheckHealth::new(Arc::new(FakeHealthCheck {
        healthy: true,
    })));
    let static_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("frontend")
        .join("dist");

    for path in ["/api/does-not-exist", "/api/nested/unknown", "/api"] {
        let app = build_router(Arc::clone(&check_health), static_dir.clone());
        let response = app
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap();

        assert_eq!(
            response.status(),
            StatusCode::NOT_FOUND,
            "expected 404 for {path}"
        );
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            content_type.starts_with("application/json"),
            "expected application/json for {path}, got: {content_type}"
        );

        let body_bytes = response.into_body().collect().await.unwrap().to_bytes();
        let payload: Value =
            serde_json::from_slice(&body_bytes).expect("404 response must be valid JSON");
        validate_against_definition("ApiError", &payload);
        assert_eq!(payload["code"], "NOT_FOUND");
    }
}

#[tokio::test]
async fn spa_routes_and_static_assets_serve_html_and_es_modules() {
    let temp_dir = std::env::temp_dir().join(format!(
        "spotify_adviento_spa_test_{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&temp_dir).unwrap();
    std::fs::write(
        temp_dir.join("index.html"),
        r#"<!doctype html><html><body><div id="app"></div><script type="module" src="/main.js"></script></body></html>"#,
    )
    .unwrap();
    std::fs::write(temp_dir.join("main.js"), "export const ok = true;\n").unwrap();

    let check_health = Arc::new(CheckHealth::new(Arc::new(FakeHealthCheck {
        healthy: true,
    })));

    for spa_path in ["/create", "/c/AbCdEfGhIjKlMnOpQrStUv"] {
        let app = build_router(Arc::clone(&check_health), temp_dir.clone());
        let response = app
            .oneshot(
                Request::builder()
                    .uri(spa_path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(
            response.status(),
            StatusCode::OK,
            "expected 200 OK for SPA path {spa_path}"
        );
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            content_type.starts_with("text/html"),
            "expected text/html for {spa_path}, got: {content_type}"
        );

        let body_bytes = response.into_body().collect().await.unwrap().to_bytes();
        let html = String::from_utf8(body_bytes.to_vec()).unwrap();
        assert!(html.contains(r#"<script type="module""#));
    }

    let app = build_router(Arc::clone(&check_health), temp_dir.clone());
    let asset_response = app
        .oneshot(
            Request::builder()
                .uri("/main.js")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(asset_response.status(), StatusCode::OK);

    let _ = std::fs::remove_dir_all(&temp_dir);
}
