mod common;

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use chrono::{TimeZone, Utc};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

use common::{EmptyCatalog, FixedClock, InMemoryCalendarRepository};
use spotify_adviento::application::calendar::{CalendarRepository, ShareTokenGenerator};
use spotify_adviento::application::clock::Clock;
use spotify_adviento::application::creator_tracks::{
    CatalogFuture, CreatorTrack, SpotifyCatalogError, SpotifyCatalogPort, TrackCache,
};
use spotify_adviento::application::health::{CheckHealth, HealthCheckError, HealthCheckPort};
use spotify_adviento::domain::calendar::SpotifyTrackId;
use spotify_adviento::infrastructure::http::auth::CreatorAuthConfig;
use spotify_adviento::infrastructure::http::creator_tracks::CreatorTrackServices;
use spotify_adviento::infrastructure::http::{CalendarServices, build_router};
use spotify_adviento::infrastructure::share_token::CsprngShareTokenGenerator;

const SECRET: &str = "super-secret-creator-key";
const ID_A: &str = "4uLU6hMCjMI75M1A2tKUQC";
const ID_B: &str = "11dFghVXANMlKmJXsNCbNl";

struct HealthyDb;

impl HealthCheckPort for HealthyDb {
    fn check_database(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<(), HealthCheckError>> + Send + '_>> {
        Box::pin(async { Ok(()) })
    }
}

fn track(id: &str, title: &str) -> CreatorTrack {
    CreatorTrack {
        spotify_track_id: SpotifyTrackId::parse(id).unwrap(),
        title: title.to_string(),
        artist: "Artist One, Artist Two".to_string(),
        album: "Album (Live)".to_string(),
        cover_url: "https://i.scdn.co/image/ab67616d0000b273".to_string(),
    }
}

#[derive(Default)]
struct ScriptedCatalog {
    search_calls: AtomicUsize,
    search_result: Mutex<Option<Result<Vec<CreatorTrack>, SpotifyCatalogError>>>,
    tracks: Mutex<HashMap<String, CreatorTrack>>,
    get_error: Mutex<Option<SpotifyCatalogError>>,
}

impl SpotifyCatalogPort for ScriptedCatalog {
    fn search_tracks<'a>(&'a self, _query: &'a str) -> CatalogFuture<'a, Vec<CreatorTrack>> {
        self.search_calls.fetch_add(1, Ordering::SeqCst);
        let result = self.search_result.lock().unwrap().clone();
        Box::pin(async move { result.unwrap_or(Ok(vec![])) })
    }

    fn get_track<'a>(&'a self, id: &'a SpotifyTrackId) -> CatalogFuture<'a, Option<CreatorTrack>> {
        if let Some(err) = self.get_error.lock().unwrap().clone() {
            return Box::pin(async move { Err(err) });
        }
        let found = self.tracks.lock().unwrap().get(id.as_str()).cloned();
        Box::pin(async move { Ok(found) })
    }
}

fn router_with(services: CreatorTrackServices) -> Router {
    let check_health = Arc::new(CheckHealth::new(Arc::new(HealthyDb)));
    let calendar_repo: Arc<dyn CalendarRepository> = Arc::new(InMemoryCalendarRepository::empty());
    let clock: Arc<dyn Clock> = Arc::new(FixedClock {
        now: Utc.with_ymd_and_hms(2026, 12, 2, 12, 0, 0).unwrap(),
    });
    let calendars = CalendarServices::new(
        calendar_repo,
        clock,
        Arc::new(EmptyCatalog),
        Arc::new(TrackCache::default()),
        Arc::new(CsprngShareTokenGenerator) as Arc<dyn ShareTokenGenerator>,
    );
    build_router(
        check_health,
        calendars,
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dist-missing"),
        CreatorAuthConfig::new(SECRET, false),
        services,
    )
}

fn router(catalog: &Arc<ScriptedCatalog>) -> Router {
    router_with(CreatorTrackServices::new(catalog.clone()))
}

async fn send(app: &Router, req: Request<Body>) -> (StatusCode, HeaderMap, Value) {
    let response = app.clone().oneshot(req).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let payload = serde_json::from_slice(&bytes).expect("response must be JSON");
    (status, headers, payload)
}

async fn login_cookie(app: &Router) -> String {
    let (status, headers, _) = send(
        app,
        Request::builder()
            .method("POST")
            .uri("/api/creator/session")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(format!(r#"{{"secret":"{SECRET}"}}"#)))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    headers
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string()
}

async fn get_authed(app: &Router, cookie: &str, uri: &str) -> (StatusCode, HeaderMap, Value) {
    send(
        app,
        Request::builder()
            .uri(uri)
            .header(header::COOKIE, cookie)
            .body(Body::empty())
            .unwrap(),
    )
    .await
}

fn validate(definition: &str, instance: &Value) {
    let raw = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../contracts/api.schema.json"),
    )
    .unwrap();
    let root: Value = serde_json::from_str(&raw).unwrap();
    let wrapper = serde_json::json!({
        "$schema": "http://json-schema.org/draft-07/schema#",
        "$ref": format!("urn:spotify-advent:api#/definitions/{definition}"),
    });
    let registry = jsonschema::Registry::new()
        .add(
            "urn:spotify-advent:api",
            jsonschema::Resource::from_contents(root),
        )
        .unwrap()
        .prepare()
        .unwrap();
    let validator = jsonschema::options()
        .with_draft(jsonschema::Draft::Draft7)
        .with_registry(&registry)
        .should_validate_formats(true)
        .build(&wrapper)
        .unwrap();
    let errors: Vec<String> = validator
        .iter_errors(instance)
        .map(|e| e.to_string())
        .collect();
    assert!(
        errors.is_empty(),
        "{definition} invalid: {instance}\n{errors:#?}"
    );
}

#[tokio::test]
async fn track_endpoints_require_a_creator_session() {
    let catalog = Arc::new(ScriptedCatalog::default());
    let app = router(&catalog);

    for uri in [
        "/api/creator/tracks/search?q=hello".to_string(),
        format!("/api/creator/tracks/{ID_A}"),
    ] {
        let (status, _, payload) = send(
            &app,
            Request::builder().uri(&uri).body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}");
        validate("ApiError", &payload);
        assert_eq!(payload["code"], "UNAUTHORIZED");
    }
    assert_eq!(catalog.search_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn search_returns_schema_valid_tracks_in_native_order() {
    let catalog = Arc::new(ScriptedCatalog::default());
    *catalog.search_result.lock().unwrap() =
        Some(Ok(vec![track(ID_B, "Live Take"), track(ID_A, "Studio")]));
    let app = router(&catalog);
    let cookie = login_cookie(&app).await;

    let (status, _, payload) = get_authed(
        &app,
        &cookie,
        "/api/creator/tracks/search?q=%20hello%20world%20",
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    validate("CreatorTrackSearchResponse", &payload);
    let tracks = payload["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0]["title"], "Live Take");
    assert_eq!(tracks[0]["spotify_uri"], format!("spotify:track:{ID_B}"));
    assert_eq!(
        tracks[1]["spotify_url"],
        format!("https://open.spotify.com/track/{ID_A}")
    );
    assert_eq!(tracks[0]["album"], "Album (Live)");
}

#[tokio::test]
async fn search_rejects_missing_blank_and_overlong_q_with_400() {
    let catalog = Arc::new(ScriptedCatalog::default());
    let app = router(&catalog);
    let cookie = login_cookie(&app).await;
    let too_long = format!("/api/creator/tracks/search?q={}", "a".repeat(201));

    for uri in [
        "/api/creator/tracks/search",
        "/api/creator/tracks/search?q=",
        "/api/creator/tracks/search?q=%20%20",
        too_long.as_str(),
    ] {
        let (status, _, payload) = get_authed(&app, &cookie, uri).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}");
        validate("ApiError", &payload);
        assert_eq!(payload["code"], "INVALID_REQUEST");
    }
    assert_eq!(catalog.search_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn search_serves_repeated_queries_from_cache() {
    let catalog = Arc::new(ScriptedCatalog::default());
    *catalog.search_result.lock().unwrap() = Some(Ok(vec![track(ID_A, "Studio")]));
    let app = router(&catalog);
    let cookie = login_cookie(&app).await;

    for _ in 0..3 {
        let (status, _, _) = get_authed(&app, &cookie, "/api/creator/tracks/search?q=abba").await;
        assert_eq!(status, StatusCode::OK);
    }
    assert_eq!(catalog.search_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn get_track_returns_creator_track_404_and_400() {
    let catalog = Arc::new(ScriptedCatalog::default());
    catalog
        .tracks
        .lock()
        .unwrap()
        .insert(ID_A.to_string(), track(ID_A, "Studio"));
    let app = router(&catalog);
    let cookie = login_cookie(&app).await;

    let (status, _, payload) =
        get_authed(&app, &cookie, &format!("/api/creator/tracks/{ID_A}")).await;
    assert_eq!(status, StatusCode::OK);
    validate("CreatorTrack", &payload);
    assert_eq!(payload["spotify_track_id"], ID_A);

    let (status, _, payload) =
        get_authed(&app, &cookie, &format!("/api/creator/tracks/{ID_B}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    validate("ApiError", &payload);
    assert_eq!(payload["code"], "NOT_FOUND");

    for bad in ["short", "4uLU6hMCjMI75M1A2tKUQ-", "4uLU6hMCjMI75M1A2tKUQCX"] {
        let (status, _, payload) =
            get_authed(&app, &cookie, &format!("/api/creator/tracks/{bad}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
        validate("ApiError", &payload);
        assert_eq!(payload["code"], "INVALID_REQUEST");
    }
}

#[tokio::test]
async fn upstream_429_maps_to_429_rate_limited_with_retry_after() {
    let catalog = Arc::new(ScriptedCatalog::default());
    *catalog.search_result.lock().unwrap() = Some(Err(SpotifyCatalogError::RateLimited {
        retry_after_secs: Some(12),
    }));
    *catalog.get_error.lock().unwrap() = Some(SpotifyCatalogError::RateLimited {
        retry_after_secs: Some(3),
    });
    let app = router(&catalog);
    let cookie = login_cookie(&app).await;

    let (status, headers, payload) =
        get_authed(&app, &cookie, "/api/creator/tracks/search?q=abba").await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(headers.get(header::RETRY_AFTER).unwrap(), "12");
    validate("ApiError", &payload);
    assert_eq!(payload["code"], "RATE_LIMITED");

    let (status, headers, payload) =
        get_authed(&app, &cookie, &format!("/api/creator/tracks/{ID_A}")).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(headers.get(header::RETRY_AFTER).unwrap(), "3");
    validate("ApiError", &payload);
    assert_eq!(payload["code"], "RATE_LIMITED");
}

#[tokio::test]
async fn upstream_failures_map_to_502_spotify_upstream_error() {
    let catalog = Arc::new(ScriptedCatalog::default());
    *catalog.search_result.lock().unwrap() =
        Some(Err(SpotifyCatalogError::Upstream("status 503".into())));
    *catalog.get_error.lock().unwrap() = Some(SpotifyCatalogError::Upstream("timeout".into()));
    let app = router(&catalog);
    let cookie = login_cookie(&app).await;

    for uri in [
        "/api/creator/tracks/search?q=abba".to_string(),
        format!("/api/creator/tracks/{ID_A}"),
    ] {
        let (status, _, payload) = get_authed(&app, &cookie, &uri).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY, "{uri}");
        validate("ApiError", &payload);
        assert_eq!(payload["code"], "SPOTIFY_UPSTREAM_ERROR");
    }
}

#[tokio::test]
async fn track_routes_are_rate_limited_per_client() {
    let catalog = Arc::new(ScriptedCatalog::default());
    let app = router_with(
        CreatorTrackServices::new(catalog.clone()).with_rate_limit(2, Duration::from_secs(60)),
    );
    let cookie = login_cookie(&app).await;

    for _ in 0..2 {
        let (status, _, _) = get_authed(&app, &cookie, "/api/creator/tracks/search?q=a").await;
        assert_eq!(status, StatusCode::OK);
    }
    let (status, headers, payload) =
        get_authed(&app, &cookie, "/api/creator/tracks/search?q=b").await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(headers.get(header::RETRY_AFTER).is_some());
    validate("ApiError", &payload);
    assert_eq!(payload["code"], "RATE_LIMITED");
}

#[tokio::test]
async fn track_rate_limit_is_keyed_by_creator_session_not_peer_ip() {
    let catalog = Arc::new(ScriptedCatalog::default());
    let app = router_with(
        CreatorTrackServices::new(catalog.clone()).with_rate_limit(1, Duration::from_secs(60)),
    );
    let first = login_cookie(&app).await;
    // Session tokens embed a second-resolution expiry; wait so the second one differs.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let second = login_cookie(&app).await;
    assert_ne!(first, second);

    let uri = "/api/creator/tracks/search?q=a";
    assert_eq!(get_authed(&app, &first, uri).await.0, StatusCode::OK);
    assert_eq!(
        get_authed(&app, &first, uri).await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
    // Same (missing) peer address, different session: independent budget.
    assert_eq!(get_authed(&app, &second, uri).await.0, StatusCode::OK);
}
