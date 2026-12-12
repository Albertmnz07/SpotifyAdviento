use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;
use uuid::Uuid;

use spotify_adviento::application::calendar::{
    CalendarRepository, CalendarRepositoryError, GetCalendarByShareLink,
};
use spotify_adviento::application::clock::Clock;
use spotify_adviento::application::health::{CheckHealth, HealthCheckError, HealthCheckPort};
use spotify_adviento::domain::calendar::{
    CalendarTimezone, CalendarTitle, ShareLink, SpotifyTrackId, StoredCalendar, StoredCalendarDay,
    Track,
};
use spotify_adviento::infrastructure::http::build_router;

struct FakeHealthCheck {
    healthy: bool,
}

impl HealthCheckPort for FakeHealthCheck {
    fn check_database(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<(), HealthCheckError>> + Send + '_>> {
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

struct FixedClock {
    now: DateTime<Utc>,
}

impl Clock for FixedClock {
    fn now_utc(&self) -> DateTime<Utc> {
        self.now
    }
}

struct FakeCalendarRepository {
    calendars: HashMap<String, StoredCalendar>,
}

impl FakeCalendarRepository {
    fn empty() -> Self {
        Self {
            calendars: HashMap::new(),
        }
    }

    fn with_calendars(items: Vec<StoredCalendar>) -> Self {
        let calendars = items
            .into_iter()
            .map(|c| (c.share_link.as_str().to_string(), c))
            .collect();
        Self { calendars }
    }
}

impl CalendarRepository for FakeCalendarRepository {
    fn find_by_share_link(
        &self,
        share_link: &ShareLink,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<Option<StoredCalendar>, CalendarRepositoryError>>
                + Send
                + '_,
        >,
    > {
        let found = self.calendars.get(share_link.as_str()).cloned();
        Box::pin(async move { Ok(found) })
    }
}

fn default_static_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("frontend")
        .join("dist")
}

fn build_test_router_with_calendar(
    healthy: bool,
    calendar_repo: Arc<dyn CalendarRepository>,
    now: DateTime<Utc>,
    static_dir: PathBuf,
) -> Router {
    let check_health = Arc::new(CheckHealth::new(Arc::new(FakeHealthCheck { healthy })));
    let get_calendar = Arc::new(GetCalendarByShareLink::new(
        calendar_repo,
        Arc::new(FixedClock { now }),
    ));
    build_router(check_health, get_calendar, static_dir)
}

fn build_test_router(healthy: bool, static_dir: PathBuf) -> Router {
    build_test_router_with_calendar(
        healthy,
        Arc::new(FakeCalendarRepository::empty()),
        Utc.with_ymd_and_hms(2026, 12, 2, 12, 0, 0).unwrap(),
        static_dir,
    )
}

async fn get_json_from_router(app: Router, uri: &str) -> (StatusCode, Value) {
    let response = app
        .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();

    let status = response.status();
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(
        content_type.starts_with("application/json"),
        "expected application/json Content-Type for {uri}, got: {content_type}"
    );

    let body_bytes = response.into_body().collect().await.unwrap().to_bytes();
    let payload: Value = serde_json::from_slice(&body_bytes).expect("response must be valid JSON");
    (status, payload)
}

async fn get_json(healthy: bool, uri: &str) -> (StatusCode, Value) {
    let app = build_test_router(healthy, default_static_dir());
    get_json_from_router(app, uri).await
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
    let (status, payload) = get_json(true, "/api/health").await;

    assert_eq!(status, StatusCode::OK);
    validate_against_definition("HealthResponse", &payload);
    assert_eq!(payload["status"], "ok");
}

#[tokio::test]
async fn get_api_health_returns_503_service_unavailable_matching_api_error_schema_when_db_fails() {
    let (status, payload) = get_json(false, "/api/health").await;

    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    validate_against_definition("ApiError", &payload);
    assert_eq!(payload["code"], "SERVICE_UNAVAILABLE");
}

#[tokio::test]
async fn unmatched_api_routes_return_404_json_api_error_never_html() {
    for path in ["/api/does-not-exist", "/api/nested/unknown", "/api"] {
        let (status, payload) = get_json(true, path).await;

        assert_eq!(status, StatusCode::NOT_FOUND, "expected 404 for {path}");
        validate_against_definition("ApiError", &payload);
        assert_eq!(payload["code"], "NOT_FOUND");
    }
}

#[tokio::test]
async fn get_api_calendar_returns_200_matching_calendar_response_schema_without_spoilers() {
    let token = "AbCdEfGhIjKlMnOpQrStUv";
    let discovered_at = Utc.with_ymd_and_hms(2026, 12, 1, 8, 0, 0).unwrap();

    let calendar = StoredCalendar {
        id: Uuid::new_v4(),
        share_link: ShareLink::parse(token).unwrap(),
        title: CalendarTitle::parse_or_default(Some("Holiday Mix")).unwrap(),
        timezone: CalendarTimezone::parse("Europe/Madrid").unwrap(),
        start_date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
        end_date: NaiveDate::from_ymd_opt(2026, 12, 3).unwrap(),
        days: vec![
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
                track: Track {
                    spotify_track_id: SpotifyTrackId::parse("4cOdK2wGLETKBW3PvgPWqT").unwrap(),
                    title: "Never Gonna Give You Up".to_string(),
                    artist: "Rick Astley".to_string(),
                    cover_url: "https://i.scdn.co/image/cover1".to_string(),
                    is_available: true,
                },
                discovered_at: Some(discovered_at),
            },
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 2).unwrap(),
                track: Track {
                    spotify_track_id: SpotifyTrackId::parse("7qiZfU4dY1lWllzX7mPBI3").unwrap(),
                    title: "Secret Available Track".to_string(),
                    artist: "Hidden Artist".to_string(),
                    cover_url: "https://i.scdn.co/image/cover2".to_string(),
                    is_available: true,
                },
                discovered_at: None,
            },
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 3).unwrap(),
                track: Track {
                    spotify_track_id: SpotifyTrackId::parse("3n3Ppam7vgaVa1iaRUc9Lp").unwrap(),
                    title: "Secret Future Track".to_string(),
                    artist: "Future Artist".to_string(),
                    cover_url: "https://i.scdn.co/image/cover3".to_string(),
                    is_available: true,
                },
                discovered_at: None,
            },
        ],
    };

    let app = build_test_router_with_calendar(
        true,
        Arc::new(FakeCalendarRepository::with_calendars(vec![calendar])),
        // 2026-12-01 23:30:00 UTC -> 2026-12-02 00:30:00 CET in Europe/Madrid
        Utc.with_ymd_and_hms(2026, 12, 1, 23, 30, 0).unwrap(),
        default_static_dir(),
    );

    let (status, payload) = get_json_from_router(app, &format!("/api/calendars/{token}")).await;

    assert_eq!(status, StatusCode::OK);
    validate_against_definition("CalendarResponse", &payload);

    assert_eq!(payload["title"], "Holiday Mix");
    assert_eq!(payload["timezone"], "Europe/Madrid");
    assert_eq!(payload["start_date"], "2026-12-01");
    assert_eq!(payload["end_date"], "2026-12-03");
    assert_eq!(payload["current_date"], "2026-12-02");

    let days = payload["days"].as_array().expect("days must be array");
    assert_eq!(days.len(), 3);

    // Day 1: discovered -> has track, runtime-derived URI & URL, no discovered_at
    assert_eq!(days[0]["date"], "2026-12-01");
    assert_eq!(days[0]["state"], "discovered");
    assert!(days[0].get("discovered_at").is_none());
    assert_eq!(
        days[0]["track"]["spotify_uri"],
        "spotify:track:4cOdK2wGLETKBW3PvgPWqT"
    );
    assert_eq!(
        days[0]["track"]["spotify_url"],
        "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT"
    );

    // Day 2: available -> zero track spoiler fields
    assert_eq!(days[1]["date"], "2026-12-02");
    assert_eq!(days[1]["state"], "available");
    assert!(
        days[1].get("track").is_none(),
        "available day must omit track completely"
    );

    // Day 3: locked -> zero track spoiler fields
    assert_eq!(days[2]["date"], "2026-12-03");
    assert_eq!(days[2]["state"], "locked");
    assert!(
        days[2].get("track").is_none(),
        "locked day must omit track completely"
    );
}

#[tokio::test]
async fn get_api_calendar_returns_uniform_404_for_unknown_and_malformed_tokens() {
    let mut payloads = Vec::new();
    for path in [
        "/api/calendars/UnknownValid22CharTokn",
        "/api/calendars/short",
        "/api/calendars/invalid!chars@in#token",
    ] {
        let (status, payload) = get_json(true, path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "expected 404 for {path}");
        validate_against_definition("ApiError", &payload);
        assert_eq!(payload["code"], "NOT_FOUND");
        payloads.push(payload);
    }

    assert_eq!(
        payloads[0], payloads[1],
        "unknown and short malformed tokens must return identical 404 payload"
    );
    assert_eq!(
        payloads[0], payloads[2],
        "unknown and invalid-char malformed tokens must return identical 404 payload"
    );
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

    for spa_path in [
        "/create",
        "/create/",
        "/c/AbCdEfGhIjKlMnOpQrStUv",
        "/c/abc1234567890123456789/",
    ] {
        let app = build_test_router(true, temp_dir.clone());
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

    let app = build_test_router(true, temp_dir.clone());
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
