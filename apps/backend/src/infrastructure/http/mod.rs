pub mod auth;
pub mod creator_tracks;
pub mod error;
pub mod rate_limit;

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::rejection::JsonRejection;
use axum::extract::{FromRef, Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use tower_http::services::{ServeDir, ServeFile};

use crate::application::calendar::{
    CalendarRepository, DiscoverCalendarDay, DiscoverCalendarDayError, GetCalendarByShareLink,
    GetCalendarError, PublishCalendar, PublishCalendarDayInput, PublishCalendarError,
    PublishCalendarInput, ShareLinkGenerator,
};
use crate::application::clock::Clock;
use crate::application::creator_tracks::{SpotifyCatalogPort, TrackCache};
use crate::application::health::{CheckHealth, HealthCheckError};
use crate::domain::HealthStatus;
use crate::domain::calendar::{CalendarDayView, CalendarView, Track};
use crate::infrastructure::http::auth::{
    CreatorAuth, CreatorAuthConfig, delete_creator_session, get_creator_session,
    post_creator_session, require_creator_session,
};
use crate::infrastructure::http::creator_tracks::{
    CreatorTrackServices, get_track_handler, rate_limit_creator_tracks, search_tracks_handler,
};
use crate::infrastructure::http::error::ApiErrorResponse;

#[derive(Clone)]
pub struct CalendarServices {
    pub get_calendar: Arc<GetCalendarByShareLink>,
    pub discover_calendar_day: Arc<DiscoverCalendarDay>,
    pub publish_calendar: Arc<PublishCalendar>,
}

impl CalendarServices {
    pub fn new(
        repository: Arc<dyn CalendarRepository>,
        clock: Arc<dyn Clock>,
        catalog: Arc<dyn SpotifyCatalogPort>,
        tracks_cache: Arc<TrackCache>,
        share_link_generator: Arc<dyn ShareLinkGenerator>,
    ) -> Self {
        Self {
            get_calendar: Arc::new(GetCalendarByShareLink::new(
                Arc::clone(&repository),
                Arc::clone(&catalog),
                Arc::clone(&clock),
            )),
            discover_calendar_day: Arc::new(DiscoverCalendarDay::new(
                Arc::clone(&repository),
                Arc::clone(&clock),
            )),
            publish_calendar: Arc::new(PublishCalendar::new(
                repository,
                catalog,
                tracks_cache,
                clock,
                share_link_generator,
            )),
        }
    }
}

#[derive(Clone)]
pub(crate) struct AppState {
    check_health: Arc<CheckHealth>,
    creator_auth: Arc<CreatorAuth>,
    calendars: CalendarServices,
    creator_tracks: Arc<CreatorTrackServices>,
}

impl FromRef<AppState> for Arc<CreatorAuth> {
    fn from_ref(state: &AppState) -> Self {
        Arc::clone(&state.creator_auth)
    }
}

#[derive(Debug, Serialize)]
struct HealthResponseDto {
    status: &'static str,
}

#[derive(Debug, Serialize)]
struct TrackDto {
    spotify_track_id: String,
    title: String,
    artist: String,
    cover_url: String,
    is_available: bool,
    spotify_uri: String,
    spotify_url: String,
}

impl From<Track> for TrackDto {
    fn from(track: Track) -> Self {
        let spotify_uri = track.spotify_uri();
        let spotify_url = track.spotify_url();
        Self {
            spotify_track_id: track.spotify_track_id.as_str().to_string(),
            title: track.title,
            artist: track.artist,
            cover_url: track.cover_url,
            is_available: track.is_available,
            spotify_uri,
            spotify_url,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum CalendarDayDto {
    Locked { date: NaiveDate },
    Available { date: NaiveDate },
    Discovered { date: NaiveDate, track: TrackDto },
}

impl From<CalendarDayView> for CalendarDayDto {
    fn from(day: CalendarDayView) -> Self {
        match day {
            CalendarDayView::Locked { date } => Self::Locked { date },
            CalendarDayView::Available { date } => Self::Available { date },
            CalendarDayView::Discovered { date, track } => Self::Discovered {
                date,
                track: TrackDto::from(track),
            },
        }
    }
}

#[derive(Debug, Serialize)]
struct CalendarResponseDto {
    title: String,
    timezone: String,
    start_date: NaiveDate,
    end_date: NaiveDate,
    current_date: NaiveDate,
    days: Vec<CalendarDayDto>,
}

impl From<CalendarView> for CalendarResponseDto {
    fn from(view: CalendarView) -> Self {
        Self {
            title: view.title,
            timezone: view.timezone,
            start_date: view.start_date,
            end_date: view.end_date,
            current_date: view.current_date,
            days: view.days.into_iter().map(CalendarDayDto::from).collect(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PublishCalendarDayDto {
    date: String,
    spotify_track_id: String,
}

fn deserialize_non_null_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    String::deserialize(deserializer).map(Some)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PublishCalendarRequestDto {
    title: Option<String>,
    #[serde(default, deserialize_with = "deserialize_non_null_string")]
    timezone: Option<String>,
    start_date: String,
    end_date: String,
    days: Vec<PublishCalendarDayDto>,
}

#[derive(Debug, Serialize)]
struct PublishCalendarResponseDto {
    share_token: String,
    share_path: String,
}

pub fn build_router(
    check_health: Arc<CheckHealth>,
    calendars: CalendarServices,
    static_dir: PathBuf,
    creator_auth_config: CreatorAuthConfig,
    creator_tracks: CreatorTrackServices,
) -> Router {
    let state = AppState {
        check_health,
        creator_auth: Arc::new(CreatorAuth::new(creator_auth_config)),
        calendars,
        creator_tracks: Arc::new(creator_tracks),
    };
    let index_html = static_dir.join("index.html");

    let track_router = Router::new()
        .route("/tracks/search", get(search_tracks_handler))
        .route("/tracks/{spotify_track_id}", get(get_track_handler))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            rate_limit_creator_tracks,
        ));

    let protected_creator_router = track_router
        .route("/calendars", post(publish_calendar_handler))
        .fallback(api_not_found)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            require_creator_session,
        ));

    let creator_router = Router::new()
        .route(
            "/session",
            get(get_creator_session)
                .post(post_creator_session)
                .delete(delete_creator_session),
        )
        .merge(protected_creator_router);

    let api_router = Router::new()
        .route("/health", get(health_handler))
        .nest("/creator", creator_router)
        .route("/calendars/{token}", get(get_calendar_handler))
        .route(
            "/calendars/{token}/days/{date}/discover",
            post(discover_calendar_day_handler),
        )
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

async fn get_calendar_handler(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> Response {
    match state.calendars.get_calendar.execute(&token).await {
        Ok(calendar_view) => (
            StatusCode::OK,
            Json(CalendarResponseDto::from(calendar_view)),
        )
            .into_response(),
        Err(GetCalendarError::NotFound) => {
            ApiErrorResponse::not_found("Calendar not found").into_response()
        }
        Err(GetCalendarError::Repository(reason)) => {
            tracing::error!(error = %reason, "failed to fetch calendar");
            ApiErrorResponse::internal_error("Failed to load calendar").into_response()
        }
    }
}

async fn discover_calendar_day_handler(
    State(state): State<AppState>,
    Path((token, date)): Path<(String, String)>,
) -> Response {
    match state
        .calendars
        .discover_calendar_day
        .execute(&token, &date)
        .await
    {
        Ok(discovered) => (
            StatusCode::OK,
            Json(CalendarDayDto::Discovered {
                date: discovered.date,
                track: TrackDto::from(discovered.track),
            }),
        )
            .into_response(),
        Err(DiscoverCalendarDayError::InvalidDate) => {
            ApiErrorResponse::invalid_request("Date must be a valid YYYY-MM-DD calendar date")
                .into_response()
        }
        Err(DiscoverCalendarDayError::NotFound) => {
            ApiErrorResponse::not_found("Calendar day not found").into_response()
        }
        Err(DiscoverCalendarDayError::Locked) => {
            ApiErrorResponse::calendar_day_locked("This calendar day is locked until its date")
                .into_response()
        }
        Err(DiscoverCalendarDayError::Repository(reason)) => {
            tracing::error!(error = %reason, "failed to discover calendar day");
            ApiErrorResponse::internal_error("Failed to discover calendar day").into_response()
        }
    }
}

async fn publish_calendar_handler(
    State(state): State<AppState>,
    payload: Result<Json<PublishCalendarRequestDto>, JsonRejection>,
) -> Response {
    let Ok(Json(dto)) = payload else {
        return ApiErrorResponse::invalid_request("Request body must be valid JSON")
            .into_response();
    };

    let input = PublishCalendarInput {
        title: dto.title,
        timezone: dto.timezone,
        start_date: dto.start_date,
        end_date: dto.end_date,
        days: dto
            .days
            .into_iter()
            .map(|day| PublishCalendarDayInput {
                date: day.date,
                spotify_track_id: day.spotify_track_id,
            })
            .collect(),
    };

    match state.calendars.publish_calendar.execute(input).await {
        Ok(share_link) => {
            let token = share_link.as_str().to_string();
            let location = format!("/api/calendars/{token}");
            let share_path = format!("/c/{token}");
            let mut response = (
                StatusCode::CREATED,
                Json(PublishCalendarResponseDto {
                    share_token: token,
                    share_path,
                }),
            )
                .into_response();
            if let Ok(value) = HeaderValue::from_str(&location) {
                response.headers_mut().insert(header::LOCATION, value);
            }
            response
        }
        Err(PublishCalendarError::ValidationFailed(message)) => {
            ApiErrorResponse::validation_failed(message).into_response()
        }
        Err(PublishCalendarError::TrackUnresolvable(message)) => {
            ApiErrorResponse::track_unresolvable(message).into_response()
        }
        Err(PublishCalendarError::RateLimited { retry_after_secs }) => {
            let mut response =
                ApiErrorResponse::rate_limited("Spotify is rate limiting requests").into_response();
            if let Some(secs) = retry_after_secs
                && let Ok(value) = HeaderValue::from_str(&secs.to_string())
            {
                response.headers_mut().insert(header::RETRY_AFTER, value);
            }
            response
        }
        Err(PublishCalendarError::SpotifyUpstream(reason)) => {
            tracing::error!(error = %reason, "spotify upstream failure during calendar publish");
            ApiErrorResponse::spotify_upstream_error("Spotify is temporarily unavailable")
                .into_response()
        }
        Err(PublishCalendarError::Repository(reason)) => {
            tracing::error!(error = %reason, "failed to persist published calendar");
            ApiErrorResponse::internal_error("Failed to publish calendar").into_response()
        }
    }
}
