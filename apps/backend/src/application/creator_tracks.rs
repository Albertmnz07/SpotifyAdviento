use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::domain::calendar::SpotifyTrackId;

pub const MAX_SEARCH_QUERY_CHARS: usize = 200;
/// Maximum tracks returned by a search (also Spotify's maximum `limit`).
pub const MAX_SEARCH_RESULTS: usize = 10;
pub const DEFAULT_CACHE_TTL: Duration = Duration::from_secs(10 * 60);
pub const DEFAULT_CACHE_MAX_ENTRIES: usize = 500;

/// A Spotify **Track** as presented to a **Creator** while choosing songs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatorTrack {
    pub spotify_track_id: SpotifyTrackId,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover_url: String,
}

impl CreatorTrack {
    pub fn spotify_uri(&self) -> String {
        self.spotify_track_id.spotify_uri()
    }

    pub fn spotify_url(&self) -> String {
        self.spotify_track_id.spotify_url()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpotifyCatalogError {
    RateLimited { retry_after_secs: Option<u64> },
    Upstream(String),
}

pub type CatalogFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, SpotifyCatalogError>> + Send + 'a>>;

pub trait SpotifyCatalogPort: Send + Sync {
    /// Returns up to [`MAX_SEARCH_RESULTS`] tracks in Spotify's native relevance order.
    fn search_tracks<'a>(&'a self, query: &'a str) -> CatalogFuture<'a, Vec<CreatorTrack>>;

    /// Returns `None` when the track does not exist on Spotify.
    fn get_track<'a>(&'a self, id: &'a SpotifyTrackId) -> CatalogFuture<'a, Option<CreatorTrack>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreatorTrackError {
    InvalidRequest(String),
    NotFound,
    RateLimited { retry_after_secs: Option<u64> },
    Upstream(String),
}

impl From<SpotifyCatalogError> for CreatorTrackError {
    fn from(err: SpotifyCatalogError) -> Self {
        match err {
            SpotifyCatalogError::RateLimited { retry_after_secs } => {
                Self::RateLimited { retry_after_secs }
            }
            SpotifyCatalogError::Upstream(reason) => Self::Upstream(reason),
        }
    }
}

/// Small in-memory TTL cache with a hard size bound.
struct TtlCache<V: Clone> {
    ttl: Duration,
    max_entries: usize,
    entries: Mutex<HashMap<String, (Instant, V)>>,
}

impl<V: Clone> TtlCache<V> {
    fn new(ttl: Duration, max_entries: usize) -> Self {
        Self {
            ttl,
            max_entries,
            entries: Mutex::new(HashMap::new()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, (Instant, V)>> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn get(&self, key: &str) -> Option<V> {
        let mut map = self.lock();
        match map.get(key) {
            Some((stored_at, value)) if stored_at.elapsed() < self.ttl => Some(value.clone()),
            Some(_) => {
                map.remove(key);
                None
            }
            None => None,
        }
    }

    fn insert(&self, key: String, value: V) {
        if self.max_entries == 0 || self.ttl.is_zero() {
            return;
        }
        let mut map = self.lock();
        if map.len() >= self.max_entries && !map.contains_key(&key) {
            let ttl = self.ttl;
            map.retain(|_, (stored_at, _)| stored_at.elapsed() < ttl);
            if map.len() >= self.max_entries
                && let Some(oldest) = map
                    .iter()
                    .min_by_key(|(_, (stored_at, _))| *stored_at)
                    .map(|(k, _)| k.clone())
            {
                map.remove(&oldest);
            }
        }
        map.insert(key, (Instant::now(), value));
    }
}

/// Shared cache of resolved tracks, keyed by Spotify track id.
pub struct TrackCache(TtlCache<CreatorTrack>);

impl TrackCache {
    pub fn new(ttl: Duration, max_entries: usize) -> Self {
        Self(TtlCache::new(ttl, max_entries))
    }

    pub fn get(&self, id: &SpotifyTrackId) -> Option<CreatorTrack> {
        self.0.get(id.as_str())
    }

    pub fn put(&self, track: &CreatorTrack) {
        self.0
            .insert(track.spotify_track_id.as_str().to_string(), track.clone());
    }
}

impl Default for TrackCache {
    fn default() -> Self {
        Self::new(DEFAULT_CACHE_TTL, DEFAULT_CACHE_MAX_ENTRIES)
    }
}

pub struct SearchCreatorTracks {
    catalog: Arc<dyn SpotifyCatalogPort>,
    searches: TtlCache<Vec<CreatorTrack>>,
    tracks: Arc<TrackCache>,
}

impl SearchCreatorTracks {
    pub fn new(
        catalog: Arc<dyn SpotifyCatalogPort>,
        tracks: Arc<TrackCache>,
        ttl: Duration,
        max_entries: usize,
    ) -> Self {
        Self {
            catalog,
            searches: TtlCache::new(ttl, max_entries),
            tracks,
        }
    }

    pub fn with_defaults(catalog: Arc<dyn SpotifyCatalogPort>, tracks: Arc<TrackCache>) -> Self {
        Self::new(
            catalog,
            tracks,
            DEFAULT_CACHE_TTL,
            DEFAULT_CACHE_MAX_ENTRIES,
        )
    }

    pub async fn execute(&self, raw_query: &str) -> Result<Vec<CreatorTrack>, CreatorTrackError> {
        let query = raw_query.trim();
        let length = query.chars().count();
        if length == 0 || length > MAX_SEARCH_QUERY_CHARS {
            return Err(CreatorTrackError::InvalidRequest(format!(
                "q must be between 1 and {MAX_SEARCH_QUERY_CHARS} characters"
            )));
        }

        let cache_key = query.to_lowercase();
        if let Some(hit) = self.searches.get(&cache_key) {
            return Ok(hit);
        }

        let mut found = self.catalog.search_tracks(query).await?;
        found.truncate(MAX_SEARCH_RESULTS);
        for track in &found {
            self.tracks.put(track);
        }
        self.searches.insert(cache_key, found.clone());
        Ok(found)
    }
}

pub struct ResolveCreatorTrack {
    catalog: Arc<dyn SpotifyCatalogPort>,
    tracks: Arc<TrackCache>,
}

impl ResolveCreatorTrack {
    pub fn new(catalog: Arc<dyn SpotifyCatalogPort>, tracks: Arc<TrackCache>) -> Self {
        Self { catalog, tracks }
    }

    pub async fn execute(&self, raw_id: &str) -> Result<CreatorTrack, CreatorTrackError> {
        let id = SpotifyTrackId::parse(raw_id).map_err(|_| {
            CreatorTrackError::InvalidRequest(
                "spotify_track_id must be a 22-character alphanumeric Spotify id".to_string(),
            )
        })?;

        if let Some(hit) = self.tracks.get(&id) {
            return Ok(hit);
        }

        match self.catalog.get_track(&id).await? {
            Some(track) => {
                self.tracks.put(&track);
                Ok(track)
            }
            None => Err(CreatorTrackError::NotFound),
        }
    }
}
