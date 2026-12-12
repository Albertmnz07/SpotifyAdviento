use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, Request, State};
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
use crate::infrastructure::http::rate_limit::RequestRateLimiter;

pub const DEFAULT_TRACK_RATE_LIMIT_MAX_REQUESTS: usize = 60;
pub const DEFAULT_TRACK_RATE_LIMIT_WINDOW: Duration = Duration::from_secs(60);
pub struct CreatorTrackServices {
    pub search: Arc<SearchCreatorTracks>,
    pub resolve: Arc<ResolveCreatorTrack>,
    pub limiter: Arc<RequestRateLimiter>,
}

impl CreatorTrackServices {
    pub fn new(catalog: Arc<dyn SpotifyCatalogPort>) -> Self {
        Self::with_cache(catalog, Arc::new(TrackCache::default()))
    }

    pub fn with_cache(catalog: Arc<dyn SpotifyCatalogPort>, cache: Arc<TrackCache>) -> Self {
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
    // Routes sit behind `require_creator_session`, so a session cookie is always present.
    // Keying by session (not peer IP) stays correct behind a reverse proxy.
    let client_key = state
        .creator_auth
        .session_key(request.headers())
        .unwrap_or_else(|| "unknown".to_string());

    if let Some(retry_after) = state.creator_tracks.limiter.try_acquire(&client_key) {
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
