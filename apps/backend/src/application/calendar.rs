use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use chrono::{DateTime, NaiveDate, Utc};
use uuid::Uuid;

use crate::application::clock::Clock;
use crate::application::creator_tracks::{
    CreatorTrack, SpotifyCatalogError, SpotifyCatalogPort, TrackCache,
};
use crate::domain::calendar::{
    CalendarDateRange, CalendarDayAssignment, CalendarTimezone, CalendarTitle, CalendarView,
    DayDiscoveryError, DiscoveredCalendarDay, ShareLink, SpotifyTrackId, StoredCalendar,
    StoredCalendarDay, Track, parse_calendar_date, validate_day_assignments,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackMetadataUpdate<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub cover_url: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalendarRepositoryError {
    Storage(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GetCalendarError {
    NotFound,
    Repository(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoverCalendarDayError {
    InvalidDate,
    NotFound,
    Locked,
    Repository(String),
}

pub trait CalendarRepository: Send + Sync {
    fn find_by_share_link(
        &self,
        share_link: &ShareLink,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<Option<StoredCalendar>, CalendarRepositoryError>>
                + Send
                + '_,
        >,
    >;

    fn mark_day_discovered(
        &self,
        calendar_id: Uuid,
        date: NaiveDate,
    ) -> Pin<Box<dyn Future<Output = Result<(), CalendarRepositoryError>> + Send + '_>>;

    fn save_calendar<'a>(
        &'a self,
        calendar: &'a StoredCalendar,
        metadata_synced_at: DateTime<Utc>,
    ) -> Pin<Box<dyn Future<Output = Result<(), CalendarRepositoryError>> + Send + 'a>>;

    fn update_track_metadata(
        &self,
        spotify_track_id: &SpotifyTrackId,
        metadata: TrackMetadataUpdate<'_>,
        synced_at: DateTime<Utc>,
    ) -> Pin<Box<dyn Future<Output = Result<(), CalendarRepositoryError>> + Send + '_>>;

    fn mark_track_unavailable(
        &self,
        spotify_track_id: &SpotifyTrackId,
        synced_at: DateTime<Utc>,
    ) -> Pin<Box<dyn Future<Output = Result<(), CalendarRepositoryError>> + Send + '_>>;
}

pub trait ShareLinkGenerator: Send + Sync {
    fn generate(&self) -> ShareLink;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishCalendarDayInput {
    pub date: String,
    pub spotify_track_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishCalendarInput {
    pub title: Option<String>,
    pub timezone: Option<String>,
    pub start_date: String,
    pub end_date: String,
    pub days: Vec<PublishCalendarDayInput>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublishCalendarError {
    ValidationFailed(String),
    TrackUnresolvable(String),
    RateLimited { retry_after_secs: Option<u64> },
    SpotifyUpstream(String),
    Repository(String),
}

#[derive(Clone)]
pub struct PublishCalendar {
    repository: Arc<dyn CalendarRepository>,
    catalog: Arc<dyn SpotifyCatalogPort>,
    tracks_cache: Arc<TrackCache>,
    clock: Arc<dyn Clock>,
    share_link_generator: Arc<dyn ShareLinkGenerator>,
}

impl PublishCalendar {
    pub fn new(
        repository: Arc<dyn CalendarRepository>,
        catalog: Arc<dyn SpotifyCatalogPort>,
        tracks_cache: Arc<TrackCache>,
        clock: Arc<dyn Clock>,
        share_link_generator: Arc<dyn ShareLinkGenerator>,
    ) -> Self {
        Self {
            repository,
            catalog,
            tracks_cache,
            clock,
            share_link_generator,
        }
    }

    pub async fn execute(
        &self,
        input: PublishCalendarInput,
    ) -> Result<ShareLink, PublishCalendarError> {
        let title = CalendarTitle::parse_or_default(input.title.as_deref()).map_err(|_| {
            PublishCalendarError::ValidationFailed(
                "title must be at most 80 characters".to_string(),
            )
        })?;

        let timezone =
            CalendarTimezone::parse_or_default(input.timezone.as_deref()).map_err(|_| {
                PublishCalendarError::ValidationFailed(
                    "timezone must be a valid IANA time zone".to_string(),
                )
            })?;

        let start_date = parse_calendar_date(&input.start_date).map_err(|_| {
            PublishCalendarError::ValidationFailed(
                "start_date must be a valid YYYY-MM-DD date".to_string(),
            )
        })?;
        let end_date = parse_calendar_date(&input.end_date).map_err(|_| {
            PublishCalendarError::ValidationFailed(
                "end_date must be a valid YYYY-MM-DD date".to_string(),
            )
        })?;
        let range = CalendarDateRange::new(start_date, end_date).map_err(|_| {
            PublishCalendarError::ValidationFailed(
                "date range must span between 1 and 31 contiguous calendar days".to_string(),
            )
        })?;

        let mut parsed_assignments = Vec::with_capacity(input.days.len());
        for day in input.days {
            let date = parse_calendar_date(&day.date).map_err(|_| {
                PublishCalendarError::ValidationFailed(
                    "each day date must be a valid YYYY-MM-DD date".to_string(),
                )
            })?;
            let spotify_track_id = SpotifyTrackId::parse(&day.spotify_track_id).map_err(|_| {
                PublishCalendarError::ValidationFailed(
                    "each spotify_track_id must be a 22-character alphanumeric Spotify id"
                        .to_string(),
                )
            })?;
            parsed_assignments.push(CalendarDayAssignment {
                date,
                spotify_track_id,
            });
        }

        let assignments = validate_day_assignments(range, parsed_assignments).map_err(|_| {
            PublishCalendarError::ValidationFailed(
                "days must cover every date from start_date through end_date exactly once"
                    .to_string(),
            )
        })?;

        let mut resolved_tracks: HashMap<SpotifyTrackId, CreatorTrack> = HashMap::new();
        for assignment in &assignments {
            if resolved_tracks.contains_key(&assignment.spotify_track_id) {
                continue;
            }
            let track = if let Some(cached) = self.tracks_cache.get(&assignment.spotify_track_id) {
                cached
            } else {
                match self.catalog.get_track(&assignment.spotify_track_id).await {
                    Ok(Some(fetched)) => {
                        self.tracks_cache.put(&fetched);
                        fetched
                    }
                    Ok(None) => {
                        return Err(PublishCalendarError::TrackUnresolvable(format!(
                            "Track {} could not be resolved on Spotify",
                            assignment.spotify_track_id.as_str()
                        )));
                    }
                    Err(SpotifyCatalogError::RateLimited { retry_after_secs }) => {
                        return Err(PublishCalendarError::RateLimited { retry_after_secs });
                    }
                    Err(SpotifyCatalogError::Upstream(reason)) => {
                        return Err(PublishCalendarError::SpotifyUpstream(reason));
                    }
                }
            };
            resolved_tracks.insert(assignment.spotify_track_id.clone(), track);
        }

        let share_link = self.share_link_generator.generate();
        let synced_at = self.clock.now_utc();
        let days = assignments
            .into_iter()
            .map(|assignment| {
                let resolved = resolved_tracks
                    .get(&assignment.spotify_track_id)
                    .expect("every assigned track id was resolved above");
                StoredCalendarDay {
                    date: assignment.date,
                    track: Track {
                        spotify_track_id: resolved.spotify_track_id.clone(),
                        title: resolved.title.clone(),
                        artist: resolved.artist.clone(),
                        cover_url: resolved.cover_url.clone(),
                        is_available: true,
                    },
                    discovered_at: None,
                    metadata_synced_at: synced_at,
                }
            })
            .collect();

        let calendar = StoredCalendar {
            id: Uuid::new_v4(),
            share_link: share_link.clone(),
            title,
            timezone,
            start_date: range.start_date,
            end_date: range.end_date,
            days,
        };

        self.repository
            .save_calendar(&calendar, synced_at)
            .await
            .map_err(|CalendarRepositoryError::Storage(msg)| {
                PublishCalendarError::Repository(msg)
            })?;

        Ok(share_link)
    }
}

#[derive(Clone)]
pub struct GetCalendarByShareLink {
    repository: Arc<dyn CalendarRepository>,
    catalog: Arc<dyn SpotifyCatalogPort>,
    clock: Arc<dyn Clock>,
}

impl GetCalendarByShareLink {
    pub fn new(
        repository: Arc<dyn CalendarRepository>,
        catalog: Arc<dyn SpotifyCatalogPort>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            repository,
            catalog,
            clock,
        }
    }

    pub async fn execute(&self, raw_share_link: &str) -> Result<CalendarView, GetCalendarError> {
        let Ok(share_link) = ShareLink::parse(raw_share_link) else {
            return Err(GetCalendarError::NotFound);
        };

        let calendar = self
            .repository
            .find_by_share_link(&share_link)
            .await
            .map_err(|CalendarRepositoryError::Storage(msg)| GetCalendarError::Repository(msg))?;

        let Some(calendar) = calendar else {
            return Err(GetCalendarError::NotFound);
        };

        let now_utc = self.clock.now_utc();
        let stale_track_ids = calendar.stale_discovered_track_ids(now_utc);
        if !stale_track_ids.is_empty() {
            let repository = Arc::clone(&self.repository);
            let catalog = Arc::clone(&self.catalog);
            let clock = Arc::clone(&self.clock);
            tokio::spawn(async move {
                for track_id in stale_track_ids {
                    revalidate_track(&repository, &catalog, &clock, &track_id).await;
                }
            });
        }

        Ok(calendar.to_visitor_view(now_utc))
    }
}

async fn revalidate_track(
    repository: &Arc<dyn CalendarRepository>,
    catalog: &Arc<dyn SpotifyCatalogPort>,
    clock: &Arc<dyn Clock>,
    track_id: &SpotifyTrackId,
) {
    match catalog.get_track(track_id).await {
        Ok(Some(fresh)) => {
            let synced_at = clock.now_utc();
            if let Err(err) = repository
                .update_track_metadata(
                    track_id,
                    TrackMetadataUpdate {
                        title: &fresh.title,
                        artist: &fresh.artist,
                        cover_url: &fresh.cover_url,
                    },
                    synced_at,
                )
                .await
            {
                tracing::warn!(
                    track_id = %track_id.as_str(),
                    error = ?err,
                    "failed to persist refreshed track metadata"
                );
            }
        }
        Ok(None) => {
            let synced_at = clock.now_utc();
            if let Err(err) = repository.mark_track_unavailable(track_id, synced_at).await {
                tracing::warn!(
                    track_id = %track_id.as_str(),
                    error = ?err,
                    "failed to mark track unavailable"
                );
            }
        }
        Err(err) => {
            tracing::warn!(
                track_id = %track_id.as_str(),
                error = ?err,
                "transient Spotify error during background track revalidation; keeping cached metadata"
            );
        }
    }
}

#[derive(Clone)]
pub struct DiscoverCalendarDay {
    repository: Arc<dyn CalendarRepository>,
    clock: Arc<dyn Clock>,
}

impl DiscoverCalendarDay {
    pub fn new(repository: Arc<dyn CalendarRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { repository, clock }
    }

    pub async fn execute(
        &self,
        raw_share_link: &str,
        raw_date: &str,
    ) -> Result<DiscoveredCalendarDay, DiscoverCalendarDayError> {
        let Ok(date) = parse_calendar_date(raw_date) else {
            return Err(DiscoverCalendarDayError::InvalidDate);
        };

        let Ok(share_link) = ShareLink::parse(raw_share_link) else {
            return Err(DiscoverCalendarDayError::NotFound);
        };

        let calendar = self
            .repository
            .find_by_share_link(&share_link)
            .await
            .map_err(|CalendarRepositoryError::Storage(msg)| {
                DiscoverCalendarDayError::Repository(msg)
            })?;

        let Some(calendar) = calendar else {
            return Err(DiscoverCalendarDayError::NotFound);
        };

        let outcome =
            calendar
                .discover_day(date, self.clock.now_utc())
                .map_err(|err| match err {
                    DayDiscoveryError::NotFound => DiscoverCalendarDayError::NotFound,
                    DayDiscoveryError::Locked => DiscoverCalendarDayError::Locked,
                })?;

        if outcome.newly_discovered {
            self.repository
                .mark_day_discovered(calendar.id, date)
                .await
                .map_err(|CalendarRepositoryError::Storage(msg)| {
                    DiscoverCalendarDayError::Repository(msg)
                })?;
        }

        Ok(outcome.day)
    }
}
