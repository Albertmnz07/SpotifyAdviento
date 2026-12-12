mod common;

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use chrono::{TimeZone, Utc};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use common::{FixedClock, InMemoryCalendarRepository};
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
const TRACK_A: &str = "4uLU6hMCjMI75M1A2tKUQC";
const TRACK_B: &str = "11dFghVXANMlKmJXsNCbNl";
const TRACK_MISSING: &str = "9999999999999999999999";

struct HealthyDb;

impl HealthCheckPort for HealthyDb {
    fn check_database(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<(), HealthCheckError>> + Send + '_>> {
        Box::pin(async { Ok(()) })
    }
}

fn creator_track(id: &str, title: &str) -> CreatorTrack {
    CreatorTrack {
        spotify_track_id: SpotifyTrackId::parse(id).unwrap(),
        title: title.to_string(),
        artist: "Artist One".to_string(),
        album: "Album One".to_string(),
        cover_url: format!("https://i.scdn.co/image/{id}"),
    }
}

#[derive(Default)]
struct ScriptedCatalog {
    tracks: Mutex<HashMap<String, CreatorTrack>>,
    get_calls: AtomicUsize,
    get_error: Mutex<Option<SpotifyCatalogError>>,
}

impl ScriptedCatalog {
    fn with_tracks(items: Vec<CreatorTrack>) -> Self {
        let tracks = items
            .into_iter()
            .map(|t| (t.spotify_track_id.as_str().to_string(), t))
            .collect();
        Self {
            tracks: Mutex::new(tracks),
            get_calls: AtomicUsize::new(0),
            get_error: Mutex::new(None),
        }
    }
}

impl SpotifyCatalogPort for ScriptedCatalog {
    fn search_tracks<'a>(&'a self, _query: &'a str) -> CatalogFuture<'a, Vec<CreatorTrack>> {
        Box::pin(async { Ok(vec![]) })
    }

    fn get_track<'a>(&'a self, id: &'a SpotifyTrackId) -> CatalogFuture<'a, Option<CreatorTrack>> {
        self.get_calls.fetch_add(1, Ordering::SeqCst);
        if let Some(err) = self.get_error.lock().unwrap().clone() {
            return Box::pin(async move { Err(err) });
        }
        let found = self.tracks.lock().unwrap().get(id.as_str()).cloned();
        Box::pin(async move { Ok(found) })
    }
}

fn build_app(catalog: Arc<ScriptedCatalog>) -> Router {
    let check_health = Arc::new(CheckHealth::new(Arc::new(HealthyDb)));
    let repo: Arc<dyn CalendarRepository> = Arc::new(InMemoryCalendarRepository::empty());
    let clock: Arc<dyn Clock> = Arc::new(FixedClock {
        now: Utc.with_ymd_and_hms(2026, 12, 1, 12, 0, 0).unwrap(),
    });
    let cache = Arc::new(TrackCache::default());
    let token_gen: Arc<dyn ShareTokenGenerator> = Arc::new(CsprngShareTokenGenerator);
    let catalog_port: Arc<dyn SpotifyCatalogPort> = catalog;

    let calendars = CalendarServices::new(
        repo,
        clock,
        Arc::clone(&catalog_port),
        Arc::clone(&cache),
        token_gen,
    );
    let creator_tracks = CreatorTrackServices::with_cache(catalog_port, cache);

    build_router(
        check_health,
        calendars,
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dist-missing"),
        CreatorAuthConfig::new(SECRET, false),
        creator_tracks,
    )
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

async fn post_publish(
    app: &Router,
    cookie: Option<&str>,
    body: String,
) -> (StatusCode, HeaderMap, Value) {
    let mut builder = Request::builder()
        .method("POST")
        .uri("/api/creator/calendars")
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    send(app, builder.body(Body::from(body)).unwrap()).await
}

fn validate_schema(definition: &str, instance: &Value) {
    let raw = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../contracts/api.schema.json"),
    )
    .unwrap();
    let root: Value = serde_json::from_str(&raw).unwrap();
    let wrapper = json!({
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
    assert!(
        validator.is_valid(instance),
        "instance failed Draft-07 schema {definition}: {instance}"
    );
}

#[tokio::test]
async fn publish_requires_creator_session() {
    let catalog = Arc::new(ScriptedCatalog::default());
    let app = build_app(catalog);

    let (status, _, body) = post_publish(
        &app,
        None,
        json!({
            "start_date": "2026-12-01",
            "end_date": "2026-12-01",
            "days": [{ "date": "2026-12-01", "spotify_track_id": TRACK_A }]
        })
        .to_string(),
    )
    .await;

    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["code"], "UNAUTHORIZED");
    validate_schema("ApiError", &body);
}

#[tokio::test]
async fn publish_returns_201_with_location_schema_valid_body_and_shared_track_cache() {
    let catalog = Arc::new(ScriptedCatalog::with_tracks(vec![
        creator_track(TRACK_A, "Cached Track"),
        creator_track(TRACK_B, "Fallback Track"),
    ]));
    let app = build_app(Arc::clone(&catalog));
    let cookie = login_cookie(&app).await;

    // Resolve TRACK_A through the creator lookup endpoint first to populate the shared TrackCache.
    let (lookup_status, _, _) = send(
        &app,
        Request::builder()
            .uri(format!("/api/creator/tracks/{TRACK_A}"))
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(lookup_status, StatusCode::OK);
    assert_eq!(catalog.get_calls.load(Ordering::SeqCst), 1);

    let (status, headers, body) = post_publish(
        &app,
        Some(&cookie),
        json!({
            "title": "  Winter Countdown  ",
            "timezone": "Europe/Madrid",
            "start_date": "2026-12-01",
            "end_date": "2026-12-02",
            "days": [
                { "date": "2026-12-01", "spotify_track_id": TRACK_A },
                { "date": "2026-12-02", "spotify_track_id": TRACK_B }
            ]
        })
        .to_string(),
    )
    .await;

    assert_eq!(status, StatusCode::CREATED);
    validate_schema("PublishCalendarResponse", &body);

    let share_token = body["share_token"].as_str().unwrap();
    let share_path = body["share_path"].as_str().unwrap();
    assert_eq!(share_token.len(), 22);
    assert_eq!(share_path, format!("/c/{share_token}"));
    assert_eq!(
        headers.get(header::LOCATION).unwrap().to_str().unwrap(),
        format!("/api/calendars/{share_token}")
    );

    // TRACK_A came from the shared TrackCache, so Spotify was only called once more for TRACK_B.
    assert_eq!(catalog.get_calls.load(Ordering::SeqCst), 2);

    // The published calendar is immediately readable via GET /api/calendars/{share_token}.
    let (get_status, _, calendar_body) = send(
        &app,
        Request::builder()
            .uri(format!("/api/calendars/{share_token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(get_status, StatusCode::OK);
    validate_schema("CalendarResponse", &calendar_body);
    assert_eq!(calendar_body["title"], "Winter Countdown");
    assert_eq!(calendar_body["days"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn publish_maps_malformed_validation_unresolvable_and_upstream_errors() {
    let catalog = Arc::new(ScriptedCatalog::with_tracks(vec![creator_track(
        TRACK_A, "Song A",
    )]));
    let app = build_app(Arc::clone(&catalog));
    let cookie = login_cookie(&app).await;

    // 1. Malformed JSON -> 400 INVALID_REQUEST
    let (status, _, body) = post_publish(&app, Some(&cookie), "{bad json".to_string()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "INVALID_REQUEST");
    validate_schema("ApiError", &body);

    // 2. Unknown property (additionalProperties: false) -> 400 INVALID_REQUEST
    let (status, _, body) = post_publish(
        &app,
        Some(&cookie),
        json!({
            "start_date": "2026-12-01",
            "end_date": "2026-12-01",
            "days": [{ "date": "2026-12-01", "spotify_track_id": TRACK_A }],
            "unexpected": true
        })
        .to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "INVALID_REQUEST");
    validate_schema("ApiError", &body);

    // 3. Domain validation failure -> 422 VALIDATION_FAILED
    let (status, _, body) = post_publish(
        &app,
        Some(&cookie),
        json!({
            "timezone": "Invalid/Zone",
            "start_date": "2026-12-01",
            "end_date": "2026-12-01",
            "days": [{ "date": "2026-12-01", "spotify_track_id": TRACK_A }]
        })
        .to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "VALIDATION_FAILED");
    validate_schema("ApiError", &body);

    // 4. Unresolvable track -> 422 TRACK_UNRESOLVABLE
    let (status, _, body) = post_publish(
        &app,
        Some(&cookie),
        json!({
            "start_date": "2026-12-01",
            "end_date": "2026-12-01",
            "days": [{ "date": "2026-12-01", "spotify_track_id": TRACK_MISSING }]
        })
        .to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "TRACK_UNRESOLVABLE");
    validate_schema("ApiError", &body);

    // 5. Spotify 429 -> 429 RATE_LIMITED with Retry-After
    *catalog.get_error.lock().unwrap() = Some(SpotifyCatalogError::RateLimited {
        retry_after_secs: Some(12),
    });
    let (status, headers, body) = post_publish(
        &app,
        Some(&cookie),
        json!({
            "start_date": "2026-12-01",
            "end_date": "2026-12-01",
            "days": [{ "date": "2026-12-01", "spotify_track_id": TRACK_MISSING }]
        })
        .to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body["code"], "RATE_LIMITED");
    assert_eq!(headers.get(header::RETRY_AFTER).unwrap(), "12");
    validate_schema("ApiError", &body);

    // 6. Spotify 5xx -> 502 SPOTIFY_UPSTREAM_ERROR
    *catalog.get_error.lock().unwrap() = Some(SpotifyCatalogError::Upstream("503".to_string()));
    let (status, _, body) = post_publish(
        &app,
        Some(&cookie),
        json!({
            "start_date": "2026-12-01",
            "end_date": "2026-12-01",
            "days": [{ "date": "2026-12-01", "spotify_track_id": TRACK_MISSING }]
        })
        .to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(body["code"], "SPOTIFY_UPSTREAM_ERROR");
    validate_schema("ApiError", &body);
}
