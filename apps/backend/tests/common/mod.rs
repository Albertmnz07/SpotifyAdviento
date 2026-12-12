#![allow(dead_code)]
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration as StdDuration;

use chrono::{DateTime, NaiveDate, Utc};
use tokio::sync::Notify;
use uuid::Uuid;

use spotify_adviento::application::calendar::{
    CalendarRepository, CalendarRepositoryError, TrackMetadataUpdate,
};
use spotify_adviento::application::clock::Clock;
use spotify_adviento::application::creator_tracks::{
    CatalogFuture, CreatorTrack, SpotifyCatalogError, SpotifyCatalogPort,
};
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

    fn save_calendar<'a>(
        &'a self,
        calendar: &'a StoredCalendar,
        _metadata_synced_at: DateTime<Utc>,
    ) -> Pin<Box<dyn Future<Output = Result<(), CalendarRepositoryError>> + Send + 'a>> {
        let mut guard = self
            .calendars
            .lock()
            .expect("in-memory repository mutex poisoned");
        let token = calendar.share_link.as_str().to_string();
        if guard.contains_key(&token) {
            return Box::pin(async {
                Err(CalendarRepositoryError::Storage(
                    "duplicate share_token".to_string(),
                ))
            });
        }
        guard.insert(token, calendar.clone());
        Box::pin(async { Ok(()) })
    }

    fn update_track_metadata(
        &self,
        spotify_track_id: &SpotifyTrackId,
        metadata: TrackMetadataUpdate<'_>,
        synced_at: DateTime<Utc>,
    ) -> Pin<Box<dyn Future<Output = Result<(), CalendarRepositoryError>> + Send + '_>> {
        let mut guard = self
            .calendars
            .lock()
            .expect("in-memory repository mutex poisoned");
        for calendar in guard.values_mut() {
            for day in &mut calendar.days {
                if day.track.spotify_track_id == *spotify_track_id {
                    day.track.title = metadata.title.to_string();
                    day.track.artist = metadata.artist.to_string();
                    day.track.cover_url = metadata.cover_url.to_string();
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

impl SpotifyCatalogPort for EmptyCatalog {
    fn search_tracks<'a>(&'a self, _query: &'a str) -> CatalogFuture<'a, Vec<CreatorTrack>> {
        Box::pin(async { Ok(vec![]) })
    }

    fn get_track<'a>(&'a self, _id: &'a SpotifyTrackId) -> CatalogFuture<'a, Option<CreatorTrack>> {
        Box::pin(async { Ok(None) })
    }
}

#[derive(Default)]
pub struct PublishScriptedCatalog {
    pub tracks: Mutex<HashMap<String, CreatorTrack>>,
    pub get_calls: AtomicUsize,
    pub get_error: Mutex<Option<SpotifyCatalogError>>,
}

impl PublishScriptedCatalog {
    pub fn with_tracks(items: Vec<CreatorTrack>) -> Self {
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

impl SpotifyCatalogPort for PublishScriptedCatalog {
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

/// Scripted `SpotifyCatalogPort` double with optional release gate for non-blocking tests.
pub struct ScriptedCatalog {
    responses: Mutex<HashMap<String, Result<Option<CreatorTrack>, SpotifyCatalogError>>>,
    called_ids: Mutex<Vec<String>>,
    release_gate: Option<Arc<Notify>>,
}

impl ScriptedCatalog {
    pub fn new(
        responses: HashMap<String, Result<Option<CreatorTrack>, SpotifyCatalogError>>,
    ) -> Self {
        Self {
            responses: Mutex::new(responses),
            called_ids: Mutex::new(Vec::new()),
            release_gate: None,
        }
    }

    pub fn with_gate(
        responses: HashMap<String, Result<Option<CreatorTrack>, SpotifyCatalogError>>,
        release_gate: Arc<Notify>,
    ) -> Self {
        Self {
            responses: Mutex::new(responses),
            called_ids: Mutex::new(Vec::new()),
            release_gate: Some(release_gate),
        }
    }

    pub fn called_ids(&self) -> Vec<String> {
        self.called_ids.lock().unwrap().clone()
    }
}

impl SpotifyCatalogPort for ScriptedCatalog {
    fn search_tracks<'a>(&'a self, _query: &'a str) -> CatalogFuture<'a, Vec<CreatorTrack>> {
        Box::pin(async { Ok(vec![]) })
    }

    fn get_track<'a>(&'a self, id: &'a SpotifyTrackId) -> CatalogFuture<'a, Option<CreatorTrack>> {
        let key = id.as_str().to_string();
        Box::pin(async move {
            self.called_ids.lock().unwrap().push(key.clone());
            if let Some(gate) = &self.release_gate {
                gate.notified().await;
            }
            self.responses
                .lock()
                .unwrap()
                .get(&key)
                .cloned()
                .unwrap_or(Ok(None))
        })
    }
}

pub async fn poll_until<F, Fut, T>(mut check: F) -> T
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Option<T>>,
{
    for _ in 0..100 {
        if let Some(value) = check().await {
            return value;
        }
        tokio::time::sleep(StdDuration::from_millis(10)).await;
    }
    panic!("timed out waiting for async condition");
}
