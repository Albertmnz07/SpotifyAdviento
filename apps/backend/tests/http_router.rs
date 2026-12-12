mod common;

use std::future::Future;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;
use uuid::Uuid;

use common::{EmptyCatalog, FixedClock, InMemoryCalendarRepository};
use spotify_adviento::application::calendar::CalendarRepository;
use spotify_adviento::application::clock::Clock;
use spotify_adviento::application::creator_tracks::{
    CatalogFuture, CreatorTrack, SpotifyCatalogPort,
};
use spotify_adviento::application::health::{CheckHealth, HealthCheckError, HealthCheckPort};
use spotify_adviento::domain::calendar::{
    CalendarTimezone, CalendarTitle, ShareLink, SpotifyTrackId, StoredCalendar, StoredCalendarDay,
    Track,
};
use spotify_adviento::infrastructure::http::auth::CreatorAuthConfig;
use spotify_adviento::infrastructure::http::creator_tracks::CreatorTrackServices;
use spotify_adviento::infrastructure::http::{CalendarServices, build_router};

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

fn default_static_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("frontend")
        .join("dist")
}

const TEST_CREATOR_SECRET: &str = "super-secret-creator-key";

fn build_test_router_with_auth(
    healthy: bool,
    static_dir: PathBuf,
    auth_config: CreatorAuthConfig,
) -> Router {
    let check_health = Arc::new(CheckHealth::new(Arc::new(FakeHealthCheck { healthy })));
    let calendar_repo: Arc<dyn CalendarRepository> = Arc::new(InMemoryCalendarRepository::empty());
    let clock: Arc<dyn Clock> = Arc::new(FixedClock {
        now: Utc.with_ymd_and_hms(2026, 12, 2, 12, 0, 0).unwrap(),
    });
    let calendars = CalendarServices::new(calendar_repo, Arc::new(EmptyCatalog), clock);
    build_router(
        check_health,
        calendars,
        static_dir,
        auth_config,
        CreatorTrackServices::new(Arc::new(EmptyCatalog)),
    )
}

fn build_test_router_with_calendar_and_catalog(
    healthy: bool,
    calendar_repo: Arc<dyn CalendarRepository>,
    catalog: Arc<dyn SpotifyCatalogPort>,
    now: DateTime<Utc>,
    static_dir: PathBuf,
) -> Router {
    let check_health = Arc::new(CheckHealth::new(Arc::new(FakeHealthCheck { healthy })));
    let clock: Arc<dyn Clock> = Arc::new(FixedClock { now });
    let calendars = CalendarServices::new(calendar_repo, Arc::clone(&catalog), clock);
    build_router(
        check_health,
        calendars,
        static_dir,
        CreatorAuthConfig::new(TEST_CREATOR_SECRET, false),
        CreatorTrackServices::new(catalog),
    )
}

fn build_test_router_with_calendar(
    healthy: bool,
    calendar_repo: Arc<dyn CalendarRepository>,
    now: DateTime<Utc>,
    static_dir: PathBuf,
) -> Router {
    build_test_router_with_calendar_and_catalog(
        healthy,
        calendar_repo,
        Arc::new(EmptyCatalog),
        now,
        static_dir,
    )
}

fn build_test_router(healthy: bool, static_dir: PathBuf) -> Router {
    build_test_router_with_auth(
        healthy,
        static_dir,
        CreatorAuthConfig::new(TEST_CREATOR_SECRET, false),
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
                metadata_synced_at: discovered_at,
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
                metadata_synced_at: discovered_at,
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
                metadata_synced_at: discovered_at,
            },
        ],
    };

    let app = build_test_router_with_calendar(
        true,
        Arc::new(InMemoryCalendarRepository::with_calendars(vec![calendar])),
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
async fn get_api_calendar_returns_uniform_404_for_unknown_and_malformed_share_links() {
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
        "unknown and short malformed share links must return identical 404 payload"
    );
    assert_eq!(
        payloads[0], payloads[2],
        "unknown and invalid-char malformed share links must return identical 404 payload"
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

async fn send_json_request(
    app: Router,
    request: Request<Body>,
) -> (StatusCode, axum::http::HeaderMap, Value) {
    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(
        content_type.starts_with("application/json"),
        "expected application/json Content-Type, got: {content_type}"
    );
    let body_bytes = response.into_body().collect().await.unwrap().to_bytes();
    let payload: Value = serde_json::from_slice(&body_bytes).expect("response must be valid JSON");
    (status, headers, payload)
}

fn post_session_request(raw_body: &str) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/api/creator/session")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(raw_body.to_string()))
        .unwrap()
}

fn post_session_request_from_peer(raw_body: &str, peer: SocketAddr) -> Request<Body> {
    let mut req = post_session_request(raw_body);
    req.extensions_mut().insert(ConnectInfo(peer));
    req
}

fn extract_session_cookie_pair(headers: &axum::http::HeaderMap) -> String {
    headers
        .get(header::SET_COOKIE)
        .expect("expected Set-Cookie header")
        .to_str()
        .expect("Set-Cookie header must be valid UTF-8")
        .split(';')
        .next()
        .expect("Set-Cookie header must contain cookie pair")
        .to_string()
}

#[tokio::test]
async fn get_creator_session_without_cookie_returns_200_unauthenticated() {
    let (status, payload) = get_json(true, "/api/creator/session").await;

    assert_eq!(status, StatusCode::OK);
    validate_against_definition("CreatorSessionResponse", &payload);
    assert_eq!(payload["authenticated"], false);
}

#[tokio::test]
async fn post_creator_session_rejects_invalid_payloads_with_400_invalid_request() {
    let invalid_bodies = [
        "not-json",
        "{}",
        r#"{"secret":""}"#,
        r#"{"secret":"super-secret-creator-key","extra":true}"#,
    ];

    for raw_body in invalid_bodies {
        let app = build_test_router(true, default_static_dir());
        let (status, headers, payload) =
            send_json_request(app, post_session_request(raw_body)).await;

        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "expected 400 for body: {raw_body}"
        );
        assert!(headers.get(header::SET_COOKIE).is_none());
        validate_against_definition("ApiError", &payload);
        assert_eq!(payload["code"], "INVALID_REQUEST");
    }
}

#[tokio::test]
async fn post_creator_session_rejects_wrong_secret_with_401_unauthorized() {
    let app = build_test_router(true, default_static_dir());
    let (status, headers, payload) =
        send_json_request(app, post_session_request(r#"{"secret":"wrong-secret"}"#)).await;

    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(headers.get(header::SET_COOKIE).is_none());
    validate_against_definition("ApiError", &payload);
    assert_eq!(payload["code"], "UNAUTHORIZED");
}

#[tokio::test]
async fn post_creator_session_valid_secret_sets_cookie_and_authenticates_subsequent_session_check()
{
    for cookie_secure in [false, true] {
        let auth_config = CreatorAuthConfig::new(TEST_CREATOR_SECRET, cookie_secure);
        let app = build_test_router_with_auth(true, default_static_dir(), auth_config);
        let (status, headers, payload) = send_json_request(
            app.clone(),
            post_session_request(&format!(r#"{{"secret":"{TEST_CREATOR_SECRET}"}}"#)),
        )
        .await;

        assert_eq!(status, StatusCode::OK);
        validate_against_definition("CreatorSessionResponse", &payload);
        assert_eq!(payload["authenticated"], true);

        let set_cookie = headers
            .get(header::SET_COOKIE)
            .expect("expected Set-Cookie header")
            .to_str()
            .unwrap();
        assert!(set_cookie.starts_with("creator_session="));
        assert!(set_cookie.contains("; HttpOnly"));
        assert!(set_cookie.contains("; SameSite=Lax"));
        assert!(set_cookie.contains("; Path=/api/creator"));
        assert!(set_cookie.contains("; Max-Age=604800"));
        assert_eq!(set_cookie.contains("; Secure"), cookie_secure);

        let cookie_pair = extract_session_cookie_pair(&headers);
        let (check_status, _, check_payload) = send_json_request(
            app,
            Request::builder()
                .uri("/api/creator/session")
                .header(header::COOKIE, cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await;

        assert_eq!(check_status, StatusCode::OK);
        validate_against_definition("CreatorSessionResponse", &check_payload);
        assert_eq!(check_payload["authenticated"], true);
    }
}

#[tokio::test]
async fn rotating_creator_secret_invalidates_existing_session_cookies() {
    let app_old = build_test_router_with_auth(
        true,
        default_static_dir(),
        CreatorAuthConfig::new("old-secret-value", false),
    );
    let (status, headers, _) = send_json_request(
        app_old,
        post_session_request(r#"{"secret":"old-secret-value"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let cookie_pair = extract_session_cookie_pair(&headers);

    let app_rotated = build_test_router_with_auth(
        true,
        default_static_dir(),
        CreatorAuthConfig::new("new-rotated-secret", false),
    );
    let (check_status, _, check_payload) = send_json_request(
        app_rotated,
        Request::builder()
            .uri("/api/creator/session")
            .header(header::COOKIE, cookie_pair)
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(check_status, StatusCode::OK);
    validate_against_definition("CreatorSessionResponse", &check_payload);
    assert_eq!(check_payload["authenticated"], false);
}

#[tokio::test]
async fn tampered_or_expired_session_cookie_is_rejected_as_unauthenticated() {
    use std::sync::atomic::{AtomicU64, Ordering};

    let now = Arc::new(AtomicU64::new(1_700_000_000));
    let clock_for_auth = Arc::clone(&now);
    let auth_config = CreatorAuthConfig::new(TEST_CREATOR_SECRET, false)
        .with_now_unix(Arc::new(move || clock_for_auth.load(Ordering::Relaxed)));
    let app = build_test_router_with_auth(true, default_static_dir(), auth_config);

    let (status, headers, _) = send_json_request(
        app.clone(),
        post_session_request(&format!(r#"{{"secret":"{TEST_CREATOR_SECRET}"}}"#)),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let cookie_pair = extract_session_cookie_pair(&headers);

    // Tampered cookie (alter last character)
    let mut tampered = cookie_pair.clone();
    let replacement = if tampered.ends_with('A') { 'B' } else { 'A' };
    tampered.pop();
    tampered.push(replacement);

    let (tampered_status, _, tampered_payload) = send_json_request(
        app.clone(),
        Request::builder()
            .uri("/api/creator/session")
            .header(header::COOKIE, tampered)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(tampered_status, StatusCode::OK);
    validate_against_definition("CreatorSessionResponse", &tampered_payload);
    assert_eq!(tampered_payload["authenticated"], false);

    // Advance clock past 7-day TTL (604800 seconds)
    now.store(1_700_000_000 + 604_800, Ordering::Relaxed);
    let (expired_status, _, expired_payload) = send_json_request(
        app,
        Request::builder()
            .uri("/api/creator/session")
            .header(header::COOKIE, cookie_pair)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(expired_status, StatusCode::OK);
    validate_against_definition("CreatorSessionResponse", &expired_payload);
    assert_eq!(expired_payload["authenticated"], false);
}

#[tokio::test]
async fn post_creator_session_rate_limits_repeated_failed_attempts_with_429() {
    let app = build_test_router(true, default_static_dir());
    let first_peer: SocketAddr = "203.0.113.10:40001".parse().unwrap();
    let second_peer: SocketAddr = "203.0.113.20:40002".parse().unwrap();

    for attempt in 0..5 {
        let req = post_session_request_from_peer(r#"{"secret":"wrong-guess"}"#, first_peer);
        let (status, _, payload) = send_json_request(app.clone(), req).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "attempt {attempt} should return 401"
        );
        validate_against_definition("ApiError", &payload);
        assert_eq!(payload["code"], "UNAUTHORIZED");
    }

    // 6th attempt from same peer IP is rate-limited even with the right secret
    let blocked_req = post_session_request_from_peer(
        &format!(r#"{{"secret":"{TEST_CREATOR_SECRET}"}}"#),
        first_peer,
    );
    let (blocked_status, blocked_headers, blocked_payload) =
        send_json_request(app.clone(), blocked_req).await;
    assert_eq!(blocked_status, StatusCode::TOO_MANY_REQUESTS);
    assert!(blocked_headers.get(header::SET_COOKIE).is_none());
    assert!(blocked_headers.get(header::RETRY_AFTER).is_some());
    validate_against_definition("ApiError", &blocked_payload);
    assert_eq!(blocked_payload["code"], "RATE_LIMITED");

    // Another peer IP is not affected by the first client's rate limit
    let other_client_req = post_session_request_from_peer(
        &format!(r#"{{"secret":"{TEST_CREATOR_SECRET}"}}"#),
        second_peer,
    );
    let (other_status, _, other_payload) = send_json_request(app, other_client_req).await;
    assert_eq!(other_status, StatusCode::OK);
    validate_against_definition("CreatorSessionResponse", &other_payload);
    assert_eq!(other_payload["authenticated"], true);
}

#[tokio::test]
async fn post_creator_session_ignores_spoofed_x_forwarded_for_for_rate_limiting() {
    let app = build_test_router(true, default_static_dir());
    let peer: SocketAddr = "198.51.100.55:50000".parse().unwrap();

    for attempt in 0..5 {
        let mut req = post_session_request_from_peer(r#"{"secret":"wrong-guess"}"#, peer);
        req.headers_mut().insert(
            "x-forwarded-for",
            format!("192.0.2.{}", attempt + 1).parse().unwrap(),
        );
        let (status, _, payload) = send_json_request(app.clone(), req).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "attempt {attempt} should return 401"
        );
        validate_against_definition("ApiError", &payload);
        assert_eq!(payload["code"], "UNAUTHORIZED");
    }

    // 6th attempt from the same peer with yet another spoofed X-Forwarded-For must still be 429
    let mut blocked_req =
        post_session_request_from_peer(&format!(r#"{{"secret":"{TEST_CREATOR_SECRET}"}}"#), peer);
    blocked_req
        .headers_mut()
        .insert("x-forwarded-for", "192.0.2.99".parse().unwrap());
    let (blocked_status, blocked_headers, blocked_payload) =
        send_json_request(app, blocked_req).await;
    assert_eq!(blocked_status, StatusCode::TOO_MANY_REQUESTS);
    assert!(blocked_headers.get(header::SET_COOKIE).is_none());
    assert!(blocked_headers.get(header::RETRY_AFTER).is_some());
    validate_against_definition("ApiError", &blocked_payload);
    assert_eq!(blocked_payload["code"], "RATE_LIMITED");
}

#[tokio::test]
async fn delete_creator_session_clears_cookie_and_returns_204() {
    for cookie_secure in [false, true] {
        let auth_config = CreatorAuthConfig::new(TEST_CREATOR_SECRET, cookie_secure);
        let app = build_test_router_with_auth(true, default_static_dir(), auth_config);
        let response = app
            .oneshot(
                Request::builder()
                    .method("DELETE")
                    .uri("/api/creator/session")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        let set_cookie = response
            .headers()
            .get(header::SET_COOKIE)
            .expect("expected Set-Cookie header on logout")
            .to_str()
            .unwrap();
        assert!(set_cookie.starts_with("creator_session=;"));
        assert!(set_cookie.contains("; HttpOnly"));
        assert!(set_cookie.contains("; SameSite=Lax"));
        assert!(set_cookie.contains("; Path=/api/creator"));
        assert!(set_cookie.contains("; Max-Age=0"));
        assert_eq!(set_cookie.contains("; Secure"), cookie_secure);

        let body_bytes = response.into_body().collect().await.unwrap().to_bytes();
        assert!(body_bytes.is_empty());
    }
}

#[tokio::test]
async fn protected_creator_routes_require_valid_session_cookie() {
    let app = build_test_router(true, default_static_dir());

    for (method, uri) in [
        ("GET", "/api/creator/tracks/search?q=test"),
        ("GET", "/api/creator/tracks/4cOdK2wGLETKBW3PvgPWqT"),
        ("POST", "/api/creator/calendars"),
    ] {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        let (status, _, payload) = send_json_request(app.clone(), req).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "expected 401 for unauthenticated {method} {uri}"
        );
        validate_against_definition("ApiError", &payload);
        assert_eq!(payload["code"], "UNAUTHORIZED");
    }

    // Login to get a valid session cookie
    let (login_status, login_headers, _) = send_json_request(
        app.clone(),
        post_session_request(&format!(r#"{{"secret":"{TEST_CREATOR_SECRET}"}}"#)),
    )
    .await;
    assert_eq!(login_status, StatusCode::OK);
    let cookie_pair = extract_session_cookie_pair(&login_headers);

    // Authenticated request passes the auth middleware (reaches 404 for routes not built yet)
    let auth_req = Request::builder()
        .method("GET")
        .uri("/api/creator/calendars")
        .header(header::COOKIE, cookie_pair)
        .body(Body::empty())
        .unwrap();
    let (auth_status, _, auth_payload) = send_json_request(app, auth_req).await;
    assert_eq!(auth_status, StatusCode::NOT_FOUND);
    validate_against_definition("ApiError", &auth_payload);
    assert_eq!(auth_payload["code"], "NOT_FOUND");
}

#[tokio::test]
async fn post_discover_enforces_exact_precedence_and_validates_against_schema() {
    let token = "AbCdEfGhIjKlMnOpQrStUv";
    let synced_at = Utc.with_ymd_and_hms(2026, 12, 1, 8, 0, 0).unwrap();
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
                    title: "Day One Track".to_string(),
                    artist: "Artist One".to_string(),
                    cover_url: "https://i.scdn.co/image/cover1".to_string(),
                    is_available: true,
                },
                discovered_at: None,
                metadata_synced_at: synced_at,
            },
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 2).unwrap(),
                track: Track {
                    spotify_track_id: SpotifyTrackId::parse("7qiZfU4dY1lWllzX7mPBI3").unwrap(),
                    title: "Day Two Track".to_string(),
                    artist: "Artist Two".to_string(),
                    cover_url: "https://i.scdn.co/image/cover2".to_string(),
                    is_available: false,
                },
                discovered_at: None,
                metadata_synced_at: synced_at,
            },
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 3).unwrap(),
                track: Track {
                    spotify_track_id: SpotifyTrackId::parse("3n3Ppam7vgaVa1iaRUc9Lp").unwrap(),
                    title: "Future Track".to_string(),
                    artist: "Future Artist".to_string(),
                    cover_url: "https://i.scdn.co/image/cover3".to_string(),
                    is_available: true,
                },
                discovered_at: None,
                metadata_synced_at: synced_at,
            },
        ],
    };

    let app = build_test_router_with_calendar(
        true,
        Arc::new(InMemoryCalendarRepository::with_calendars(vec![calendar])),
        // 2026-12-01 23:30:00 UTC -> 2026-12-02 00:30:00 CET in Europe/Madrid
        Utc.with_ymd_and_hms(2026, 12, 1, 23, 30, 0).unwrap(),
        default_static_dir(),
    );

    let post_discover = |uri: String| {
        Request::builder()
            .method("POST")
            .uri(uri)
            .body(Body::empty())
            .unwrap()
    };

    // (1) Malformed date -> 400 INVALID_REQUEST (even with malformed/unknown token).
    for bad_date in ["not-a-date", "2026-12-1", "2026-02-30"] {
        let (status, _, payload) = send_json_request(
            app.clone(),
            post_discover(format!("/api/calendars/short/days/{bad_date}/discover")),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "expected 400 for malformed date {bad_date}"
        );
        validate_against_definition("ApiError", &payload);
        assert_eq!(payload["code"], "INVALID_REQUEST");
    }

    // (2) Unknown or malformed token -> 404 NOT_FOUND.
    for bad_token in ["short", "UnknownValid22CharTokn"] {
        let (status, _, payload) = send_json_request(
            app.clone(),
            post_discover(format!(
                "/api/calendars/{bad_token}/days/2026-12-01/discover"
            )),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "expected 404 for unknown/malformed token {bad_token}"
        );
        validate_against_definition("ApiError", &payload);
        assert_eq!(payload["code"], "NOT_FOUND");
    }

    // (3) Date outside [start_date, end_date] -> 404 NOT_FOUND (even if future).
    for out_of_range in ["2026-11-30", "2026-12-04"] {
        let (status, _, payload) = send_json_request(
            app.clone(),
            post_discover(format!(
                "/api/calendars/{token}/days/{out_of_range}/discover"
            )),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "expected 404 for out-of-range date {out_of_range}"
        );
        validate_against_definition("ApiError", &payload);
        assert_eq!(payload["code"], "NOT_FOUND");
    }

    // (4) Locked future date -> 403 CALENDAR_DAY_LOCKED.
    let (locked_status, _, locked_payload) = send_json_request(
        app.clone(),
        post_discover(format!("/api/calendars/{token}/days/2026-12-03/discover")),
    )
    .await;
    assert_eq!(locked_status, StatusCode::FORBIDDEN);
    validate_against_definition("ApiError", &locked_payload);
    assert_eq!(locked_payload["code"], "CALENDAR_DAY_LOCKED");

    // (5) Available date (out of order: Dec 2 before Dec 1) -> 200 OK DiscoveredCalendarDay.
    let (ok_status, _, ok_payload) = send_json_request(
        app.clone(),
        post_discover(format!("/api/calendars/{token}/days/2026-12-02/discover")),
    )
    .await;
    assert_eq!(ok_status, StatusCode::OK);
    validate_against_definition("DiscoveredCalendarDay", &ok_payload);
    assert_eq!(ok_payload["date"], "2026-12-02");
    assert_eq!(ok_payload["state"], "discovered");
    assert_eq!(ok_payload["track"]["title"], "Day Two Track");
    assert_eq!(ok_payload["track"]["is_available"], false);
    assert_eq!(
        ok_payload["track"]["spotify_uri"],
        "spotify:track:7qiZfU4dY1lWllzX7mPBI3"
    );
    assert_eq!(
        ok_payload["track"]["spotify_url"],
        "https://open.spotify.com/track/7qiZfU4dY1lWllzX7mPBI3"
    );

    // Repeat POST on already-discovered day is idempotent -> 200 OK with identical payload.
    let (repeat_status, _, repeat_payload) = send_json_request(
        app.clone(),
        post_discover(format!("/api/calendars/{token}/days/2026-12-02/discover")),
    )
    .await;
    assert_eq!(repeat_status, StatusCode::OK);
    validate_against_definition("DiscoveredCalendarDay", &repeat_payload);
    assert_eq!(repeat_payload, ok_payload);

    // Subsequent GET /api/calendars/{token} reflects shared discovery for all Visitors.
    let (get_status, get_payload) =
        get_json_from_router(app, &format!("/api/calendars/{token}")).await;
    assert_eq!(get_status, StatusCode::OK);
    validate_against_definition("CalendarResponse", &get_payload);
    assert_eq!(get_payload["days"][0]["state"], "available");
    assert_eq!(get_payload["days"][1]["state"], "discovered");
    assert_eq!(get_payload["days"][1]["track"]["title"], "Day Two Track");
    assert_eq!(get_payload["days"][2]["state"], "locked");
}

struct RevalidationStubCatalog {
    refreshed_id: String,
    refreshed_track: CreatorTrack,
}

impl SpotifyCatalogPort for RevalidationStubCatalog {
    fn search_tracks<'a>(&'a self, _query: &'a str) -> CatalogFuture<'a, Vec<CreatorTrack>> {
        Box::pin(async { Ok(vec![]) })
    }

    fn get_track<'a>(&'a self, id: &'a SpotifyTrackId) -> CatalogFuture<'a, Option<CreatorTrack>> {
        let result = if id.as_str() == self.refreshed_id {
            Some(self.refreshed_track.clone())
        } else {
            None
        };
        Box::pin(async move { Ok(result) })
    }
}

#[tokio::test]
async fn get_api_calendar_triggers_background_revalidation_and_validates_updated_and_unavailable_tracks()
 {
    let token = "HttpRevalShareLink1234";
    let now = Utc.with_ymd_and_hms(2026, 12, 10, 12, 0, 0).unwrap();
    let discovered_at = Utc.with_ymd_and_hms(2026, 12, 1, 8, 0, 0).unwrap();
    let stale_synced_at = now - Duration::hours(25);

    let refreshed_id = "4cOdK2wGLETKBW3PvgPWqT";
    let removed_id = "7qiZfU4dY1lWllzX7mPBI3";

    let calendar = StoredCalendar {
        id: Uuid::new_v4(),
        share_link: ShareLink::parse(token).unwrap(),
        title: CalendarTitle::parse_or_default(Some("Revalidation Mix")).unwrap(),
        timezone: CalendarTimezone::parse("UTC").unwrap(),
        start_date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
        end_date: NaiveDate::from_ymd_opt(2026, 12, 2).unwrap(),
        days: vec![
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
                track: Track {
                    spotify_track_id: SpotifyTrackId::parse(refreshed_id).unwrap(),
                    title: "Stale Title".to_string(),
                    artist: "Stale Artist".to_string(),
                    cover_url: "https://i.scdn.co/image/stale".to_string(),
                    is_available: true,
                },
                discovered_at: Some(discovered_at),
                metadata_synced_at: stale_synced_at,
            },
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 2).unwrap(),
                track: Track {
                    spotify_track_id: SpotifyTrackId::parse(removed_id).unwrap(),
                    title: "Soon Removed".to_string(),
                    artist: "Removed Artist".to_string(),
                    cover_url: "https://i.scdn.co/image/removed".to_string(),
                    is_available: true,
                },
                discovered_at: Some(discovered_at),
                metadata_synced_at: stale_synced_at,
            },
        ],
    };

    let repo = Arc::new(InMemoryCalendarRepository::with_calendars(vec![calendar]));
    let catalog: Arc<dyn SpotifyCatalogPort> = Arc::new(RevalidationStubCatalog {
        refreshed_id: refreshed_id.to_string(),
        refreshed_track: CreatorTrack {
            spotify_track_id: SpotifyTrackId::parse(refreshed_id).unwrap(),
            title: "Fresh Title".to_string(),
            artist: "Fresh Artist".to_string(),
            album: "Fresh Album".to_string(),
            cover_url: "https://i.scdn.co/image/fresh".to_string(),
        },
    });
    let app =
        build_test_router_with_calendar_and_catalog(true, repo, catalog, now, default_static_dir());

    // First GET returns persisted metadata immediately.
    let (status_1, payload_1) =
        get_json_from_router(app.clone(), &format!("/api/calendars/{token}")).await;
    assert_eq!(status_1, StatusCode::OK);
    validate_against_definition("CalendarResponse", &payload_1);
    assert_eq!(payload_1["days"][0]["track"]["title"], "Stale Title");
    assert_eq!(payload_1["days"][1]["track"]["is_available"], true);

    // Wait briefly for the spawned background revalidation task to finish.
    let mut payload_2 = payload_1;
    for _ in 0..50 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        let (status, payload) =
            get_json_from_router(app.clone(), &format!("/api/calendars/{token}")).await;
        assert_eq!(status, StatusCode::OK);
        if payload["days"][0]["track"]["title"] == "Fresh Title"
            && payload["days"][1]["track"]["is_available"] == false
        {
            payload_2 = payload;
            break;
        }
    }

    validate_against_definition("CalendarResponse", &payload_2);
    assert_eq!(payload_2["days"][0]["track"]["title"], "Fresh Title");
    assert_eq!(payload_2["days"][0]["track"]["artist"], "Fresh Artist");
    assert_eq!(
        payload_2["days"][0]["track"]["cover_url"],
        "https://i.scdn.co/image/fresh"
    );
    assert_eq!(payload_2["days"][0]["track"]["is_available"], true);

    assert_eq!(payload_2["days"][1]["track"]["title"], "Soon Removed");
    assert_eq!(payload_2["days"][1]["track"]["artist"], "Removed Artist");
    assert_eq!(
        payload_2["days"][1]["track"]["cover_url"],
        "https://i.scdn.co/image/removed"
    );
    assert_eq!(payload_2["days"][1]["track"]["is_available"], false);
    assert_eq!(
        payload_2["days"][1]["track"]["spotify_url"],
        format!("https://open.spotify.com/track/{removed_id}")
    );
}
