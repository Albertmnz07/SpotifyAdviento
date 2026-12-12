use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use chrono::{DateTime, NaiveDate, Utc};
use uuid::Uuid;

use crate::application::clock::Clock;
use crate::application::creator_tracks::SpotifyCatalogPort;
use crate::domain::calendar::{
    CalendarView, DayDiscoveryError, DiscoveredCalendarDay, ShareLink, SpotifyTrackId,
    StoredCalendar, parse_calendar_date,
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
