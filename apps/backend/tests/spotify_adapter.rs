use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::json;
use std::collections::HashMap;

use spotify_adviento::application::creator_tracks::{SpotifyCatalogError, SpotifyCatalogPort};
use spotify_adviento::domain::calendar::SpotifyTrackId;
use spotify_adviento::infrastructure::spotify::{SpotifyCredentials, SpotifyWebApiCatalog};

const ID_A: &str = "4uLU6hMCjMI75M1A2tKUQC";
const ID_B: &str = "11dFghVXANMlKmJXsNCbNl";

#[derive(Default)]
struct Stub {
    token_calls: AtomicUsize,
    expires_in: AtomicUsize,
    search_status: AtomicUsize,
    last_search: std::sync::Mutex<Option<HashMap<String, String>>>,
    seen_auth: std::sync::Mutex<Vec<String>>,
}

fn api_track(id: &str, name: &str) -> serde_json::Value {
    json!({
        "id": id,
        "name": name,
        "artists": [{"name": "A1"}, {"name": "A2"}],
        "album": {"name": "Album", "images": [{"url": "https://i.scdn.co/big"}, {"url": "https://i.scdn.co/small"}]}
    })
}

async fn token(State(stub): State<Arc<Stub>>, headers: HeaderMap, body: String) -> Response {
    let n = stub.token_calls.fetch_add(1, Ordering::SeqCst);
    // base64("id:secret") == "aWQ6c2VjcmV0"
    assert_eq!(
        headers.get(header::AUTHORIZATION).unwrap(),
        "Basic aWQ6c2VjcmV0"
    );
    assert_eq!(body, "grant_type=client_credentials");
    axum::Json(json!({
        "access_token": format!("token-{n}"),
        "token_type": "Bearer",
        "expires_in": stub.expires_in.load(Ordering::SeqCst),
    }))
    .into_response()
}

async fn search(
    State(stub): State<Arc<Stub>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    stub.seen_auth.lock().unwrap().push(
        headers
            .get(header::AUTHORIZATION)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string(),
    );
    *stub.last_search.lock().unwrap() = Some(q);
    match stub.search_status.load(Ordering::SeqCst) {
        429 => (StatusCode::TOO_MANY_REQUESTS, [(header::RETRY_AFTER, "9")]).into_response(),
        503 => StatusCode::SERVICE_UNAVAILABLE.into_response(),
        _ => axum::Json(json!({"tracks": {"items": [
            api_track(ID_B, "Second Id First"),
            {"id": null, "name": "Local", "artists": [{"name": "x"}], "album": {"name": "a", "images": []}},
            api_track(ID_A, "Other"),
        ]}}))
        .into_response(),
    }
}

async fn track(Path(id): Path<String>) -> Response {
    if id == ID_A {
        axum::Json(api_track(ID_A, "Found")).into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

async fn start_stub(stub: Arc<Stub>) -> SpotifyWebApiCatalog {
    let app = Router::new()
        .route("/api/token", post(token))
        .route("/v1/search", get(search))
        .route("/v1/tracks/{id}", get(track))
        .with_state(stub);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    SpotifyWebApiCatalog::with_endpoints(
        SpotifyCredentials {
            client_id: "id".into(),
            client_secret: "secret".into(),
        },
        format!("{base}/api/token"),
        base,
    )
}

fn stub_with_expiry(expires_in: usize) -> Arc<Stub> {
    let stub = Arc::new(Stub::default());
    stub.expires_in.store(expires_in, Ordering::SeqCst);
    stub
}

#[tokio::test]
async fn search_uses_client_credentials_limit_10_and_maps_tracks_in_order() {
    let stub = stub_with_expiry(3600);
    let catalog = start_stub(stub.clone()).await;

    let tracks = catalog.search_tracks("hello world").await.unwrap();

    assert_eq!(tracks.len(), 2, "tracks without a Spotify id are skipped");
    assert_eq!(tracks[0].spotify_track_id.as_str(), ID_B);
    assert_eq!(tracks[0].artist, "A1, A2");
    assert_eq!(tracks[0].album, "Album");
    assert_eq!(tracks[0].cover_url, "https://i.scdn.co/big");
    let q = stub.last_search.lock().unwrap().clone().unwrap();
    assert_eq!(q["q"], "hello world");
    assert_eq!(q["type"], "track");
    assert_eq!(q["limit"], "10");
    assert_eq!(stub.seen_auth.lock().unwrap()[0], "Bearer token-0");
}

#[tokio::test]
async fn bearer_token_is_cached_between_requests() {
    let stub = stub_with_expiry(3600);
    let catalog = start_stub(stub.clone()).await;

    catalog.search_tracks("a").await.unwrap();
    catalog.search_tracks("b").await.unwrap();

    assert_eq!(stub.token_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn bearer_token_is_renewed_before_it_expires() {
    // Lifetime shorter than the renewal margin means every request renews.
    let stub = stub_with_expiry(30);
    let catalog = start_stub(stub.clone()).await;

    catalog.search_tracks("a").await.unwrap();
    catalog.search_tracks("b").await.unwrap();

    assert_eq!(stub.token_calls.load(Ordering::SeqCst), 2);
    assert_eq!(stub.seen_auth.lock().unwrap()[1], "Bearer token-1");
}

#[tokio::test]
async fn upstream_statuses_map_to_rate_limited_and_upstream_errors() {
    let stub = stub_with_expiry(3600);
    let catalog = start_stub(stub.clone()).await;

    stub.search_status.store(429, Ordering::SeqCst);
    assert_eq!(
        catalog.search_tracks("a").await,
        Err(SpotifyCatalogError::RateLimited {
            retry_after_secs: Some(9)
        })
    );

    stub.search_status.store(503, Ordering::SeqCst);
    assert!(matches!(
        catalog.search_tracks("a").await,
        Err(SpotifyCatalogError::Upstream(_))
    ));
}

#[tokio::test]
async fn unreachable_spotify_maps_to_upstream_error() {
    let catalog = SpotifyWebApiCatalog::with_endpoints(
        SpotifyCredentials {
            client_id: "id".into(),
            client_secret: "secret".into(),
        },
        "http://127.0.0.1:1/api/token",
        "http://127.0.0.1:1",
    );
    assert!(matches!(
        catalog.search_tracks("a").await,
        Err(SpotifyCatalogError::Upstream(_))
    ));
}

#[tokio::test]
async fn get_track_returns_track_or_none_for_unknown_id() {
    let catalog = start_stub(stub_with_expiry(3600)).await;

    let found = catalog
        .get_track(&SpotifyTrackId::parse(ID_A).unwrap())
        .await
        .unwrap();
    assert_eq!(found.unwrap().title, "Found");

    let missing = catalog
        .get_track(&SpotifyTrackId::parse(ID_B).unwrap())
        .await
        .unwrap();
    assert!(missing.is_none());
}
