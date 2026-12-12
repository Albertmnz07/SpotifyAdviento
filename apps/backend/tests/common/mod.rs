#![allow(dead_code)]
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

use chrono::{DateTime, NaiveDate, Utc};
use uuid::Uuid;

use spotify_adviento::application::calendar::{CalendarRepository, CalendarRepositoryError};
use spotify_adviento::application::clock::Clock;
use spotify_adviento::domain::calendar::{ShareLink, SpotifyTrackId, StoredCalendar};

pub struct FixedClock {
    pub now: DateTime<Utc>,
}

impl Clock for FixedClock {
    fn now_utc(&self) -> DateTime<Utc> {
        self.now
    }
}

pub struct InMemoryCalendarRepository {
    calendars: Mutex<HashMap<String, StoredCalendar>>,
}

impl InMemoryCalendarRepository {
    #[allow(dead_code)]
    pub fn empty() -> Self {
        Self {
            calendars: Mutex::new(HashMap::new()),
        }
    }

    pub fn with_calendars(items: Vec<StoredCalendar>) -> Self {
        let calendars = items
            .into_iter()
            .map(|c| (c.share_link.as_str().to_string(), c))
            .collect();
        Self {
            calendars: Mutex::new(calendars),
        }
    }
}

impl CalendarRepository for InMemoryCalendarRepository {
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
        let found = self
            .calendars
            .lock()
            .expect("in-memory repository mutex poisoned")
            .get(share_link.as_str())
            .cloned();
        Box::pin(async move { Ok(found) })
    }

    fn mark_day_discovered(
        &self,
        calendar_id: Uuid,
        date: NaiveDate,
    ) -> Pin<Box<dyn Future<Output = Result<(), CalendarRepositoryError>> + Send + '_>> {
        let mut guard = self
            .calendars
            .lock()
            .expect("in-memory repository mutex poisoned");
        for calendar in guard.values_mut() {
            if calendar.id == calendar_id
                && let Some(day) = calendar.days.iter_mut().find(|d| d.date == date)
                && day.discovered_at.is_none()
            {
                day.discovered_at = Some(Utc::now());
            }
        }
        Box::pin(async { Ok(()) })
    }

    fn update_track_metadata(
        &self,
        spotify_track_id: &SpotifyTrackId,
        title: &str,
        artist: &str,
        cover_url: &str,
        synced_at: DateTime<Utc>,
    ) -> Pin<Box<dyn Future<Output = Result<(), CalendarRepositoryError>> + Send + '_>> {
        let mut guard = self
            .calendars
            .lock()
            .expect("in-memory repository mutex poisoned");
        for calendar in guard.values_mut() {
            for day in &mut calendar.days {
                if day.track.spotify_track_id == *spotify_track_id {
                    day.track.title = title.to_string();
                    day.track.artist = artist.to_string();
                    day.track.cover_url = cover_url.to_string();
                    day.track.is_available = true;
                    day.metadata_synced_at = synced_at;
                }
            }
        }
        Box::pin(async { Ok(()) })
    }

    fn mark_track_unavailable(
        &self,
        spotify_track_id: &SpotifyTrackId,
        synced_at: DateTime<Utc>,
    ) -> Pin<Box<dyn Future<Output = Result<(), CalendarRepositoryError>> + Send + '_>> {
        let mut guard = self
            .calendars
            .lock()
            .expect("in-memory repository mutex poisoned");
        for calendar in guard.values_mut() {
            for day in &mut calendar.days {
                if day.track.spotify_track_id == *spotify_track_id {
                    day.track.is_available = false;
                    day.metadata_synced_at = synced_at;
                }
            }
        }
        Box::pin(async { Ok(()) })
    }
}

/// Catalog that never finds anything; for tests that do not exercise Spotify.
#[allow(dead_code)]
pub struct EmptyCatalog;

impl spotify_adviento::application::creator_tracks::SpotifyCatalogPort for EmptyCatalog {
    fn search_tracks<'a>(
        &'a self,
        _query: &'a str,
    ) -> spotify_adviento::application::creator_tracks::CatalogFuture<
        'a,
        Vec<spotify_adviento::application::creator_tracks::CreatorTrack>,
    > {
        Box::pin(async { Ok(vec![]) })
    }

    fn get_track<'a>(
        &'a self,
        _id: &'a spotify_adviento::domain::calendar::SpotifyTrackId,
    ) -> spotify_adviento::application::creator_tracks::CatalogFuture<
        'a,
        Option<spotify_adviento::application::creator_tracks::CreatorTrack>,
    > {
        Box::pin(async { Ok(None) })
    }
}
