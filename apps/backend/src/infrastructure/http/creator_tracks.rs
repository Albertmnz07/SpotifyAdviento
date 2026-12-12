use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{ConnectInfo, Path, Query, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use crate::application::creator_tracks::{
    CreatorTrack, CreatorTrackError, ResolveCreatorTrack, SearchCreatorTracks, SpotifyCatalogPort,
    TrackCache,
};
use crate::infrastructure::http::AppState;
use crate::infrastructure::http::error::{ApiErrorCode, ApiErrorResponse};

pub const DEFAULT_TRACK_RATE_LIMIT_MAX_REQUESTS: usize = 60;
pub const DEFAULT_TRACK_RATE_LIMIT_WINDOW: Duration = Duration::from_secs(60);
const MAX_TRACKED_CLIENTS: usize = 10_000;

/// Fixed-window request limiter keyed by client.
pub struct RequestRateLimiter {
    max_requests: usize,
    window: Duration,
    clients: Mutex<HashMap<String, (Instant, usize)>>,
}

impl RequestRateLimiter {
    pub fn new(max_requests: usize, window: Duration) -> Self {
        Self {
            max_requests,
            window,
            clients: Mutex::new(HashMap::new()),
        }
    }

    /// Records a request; returns `Some(retry_after_secs)` when over the limit.
    pub fn hit(&self, client_key: &str) -> Option<u64> {
        let now = Instant::now();
        let mut clients = self.clients.lock().unwrap_or_else(|e| e.into_inner());

        if clients.len() >= MAX_TRACKED_CLIENTS && !clients.contains_key(client_key) {
            let window = self.window;
            clients.retain(|_, (start, _)| now.duration_since(*start) < window);
            if clients.len() >= MAX_TRACKED_CLIENTS {
                clients.clear();
            }
        }

        let entry = clients.entry(client_key.to_string()).or_insert((now, 0));
        if now.duration_since(entry.0) >= self.window {
            *entry = (now, 0);
        }
        if entry.1 >= self.max_requests {
            let remaining = self.window.saturating_sub(now.duration_since(entry.0));
            return Some(remaining.as_secs().max(1));
        }
        entry.1 += 1;
        None
    }
}

pub struct CreatorTrackServices {
    pub search: Arc<SearchCreatorTracks>,
    pub resolve: Arc<ResolveCreatorTrack>,
    pub limiter: Arc<RequestRateLimiter>,
}

impl CreatorTrackServices {
    pub fn new(catalog: Arc<dyn SpotifyCatalogPort>) -> Self {
        let cache = Arc::new(TrackCache::default());
        Self {
            search: Arc::new(SearchCreatorTracks::with_defaults(
                Arc::clone(&catalog),
                Arc::clone(&cache),
            )),
            resolve: Arc::new(ResolveCreatorTrack::new(catalog, cache)),
            limiter: Arc::new(RequestRateLimiter::new(
                DEFAULT_TRACK_RATE_LIMIT_MAX_REQUESTS,
                DEFAULT_TRACK_RATE_LIMIT_WINDOW,
            )),
        }
    }

    pub fn with_rate_limit(mut self, max_requests: usize, window: Duration) -> Self {
        self.limiter = Arc::new(RequestRateLimiter::new(max_requests, window));
        self
    }
}

#[derive(Debug, Serialize)]
pub struct CreatorTrackDto {
    spotify_track_id: String,
    title: String,
    artist: String,
    album: String,
    cover_url: String,
    spotify_uri: String,
    spotify_url: String,
}

impl From<CreatorTrack> for CreatorTrackDto {
    fn from(track: CreatorTrack) -> Self {
        Self {
            spotify_uri: track.spotify_uri(),
            spotify_url: track.spotify_url(),
            spotify_track_id: track.spotify_track_id.as_str().to_string(),
            title: track.title,
            artist: track.artist,
            album: track.album,
            cover_url: track.cover_url,
        }
    }
}

#[derive(Debug, Serialize)]
struct CreatorTrackSearchResponseDto {
    tracks: Vec<CreatorTrackDto>,
}

#[derive(Debug, Deserialize)]
pub struct SearchParams {
    q: Option<String>,
}

pub(crate) async fn rate_limit_creator_tracks(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let client_key = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(addr)| addr.ip().to_string())
        .unwrap_or_else(|| "unknown".to_string());

    if let Some(retry_after) = state.creator_tracks.limiter.hit(&client_key) {
        return rate_limited_response("Too many track requests", Some(retry_after));
    }
    next.run(request).await
}

pub(crate) async fn search_tracks_handler(
    State(state): State<AppState>,
    params: Result<Query<SearchParams>, QueryRejection>,
) -> Response {
    let Ok(Query(params)) = params else {
        return ApiErrorResponse::invalid_request("Invalid query string").into_response();
    };
    let Some(q) = params.q else {
        return ApiErrorResponse::invalid_request("q is required").into_response();
    };

    match state.creator_tracks.search.execute(&q).await {
        Ok(tracks) => (
            StatusCode::OK,
            Json(CreatorTrackSearchResponseDto {
                tracks: tracks.into_iter().map(CreatorTrackDto::from).collect(),
            }),
        )
            .into_response(),
        Err(err) => error_response(err),
    }
}

pub(crate) async fn get_track_handler(
    State(state): State<AppState>,
    Path(spotify_track_id): Path<String>,
) -> Response {
    match state
        .creator_tracks
        .resolve
        .execute(&spotify_track_id)
        .await
    {
        Ok(track) => (StatusCode::OK, Json(CreatorTrackDto::from(track))).into_response(),
        Err(err) => error_response(err),
    }
}

fn error_response(err: CreatorTrackError) -> Response {
    match err {
        CreatorTrackError::InvalidRequest(message) => {
            ApiErrorResponse::invalid_request(message).into_response()
        }
        CreatorTrackError::NotFound => {
            ApiErrorResponse::not_found("Track not found on Spotify").into_response()
        }
        CreatorTrackError::RateLimited { retry_after_secs } => {
            rate_limited_response("Spotify is rate limiting requests", retry_after_secs)
        }
        CreatorTrackError::Upstream(reason) => {
            tracing::error!(error = %reason, "spotify upstream failure");
            ApiErrorResponse::new(
                StatusCode::BAD_GATEWAY,
                ApiErrorCode::SpotifyUpstreamError,
                "Spotify is temporarily unavailable",
            )
            .into_response()
        }
    }
}

fn rate_limited_response(message: &str, retry_after_secs: Option<u64>) -> Response {
    let mut response = ApiErrorResponse::rate_limited(message).into_response();
    if let Some(secs) = retry_after_secs
        && let Ok(value) = HeaderValue::from_str(&secs.to_string())
    {
        response.headers_mut().insert(header::RETRY_AFTER, value);
    }
    response
}
