use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use spotify_adviento::application::creator_tracks::{
    CatalogFuture, CreatorTrack, CreatorTrackError, ResolveCreatorTrack, SearchCreatorTracks,
    SpotifyCatalogError, SpotifyCatalogPort, TrackCache,
};
use spotify_adviento::domain::calendar::SpotifyTrackId;

pub const ID_A: &str = "4uLU6hMCjMI75M1A2tKUQC";
pub const ID_B: &str = "11dFghVXANMlKmJXsNCbNl";

pub fn track(id: &str, title: &str) -> CreatorTrack {
    CreatorTrack {
        spotify_track_id: SpotifyTrackId::parse(id).unwrap(),
        title: title.to_string(),
        artist: "Artist".to_string(),
        album: "Album".to_string(),
        cover_url: "https://i.scdn.co/image/abc".to_string(),
    }
}

#[derive(Default)]
struct FakeCatalog {
    search_calls: AtomicUsize,
    get_calls: AtomicUsize,
    search_result: Mutex<Option<Result<Vec<CreatorTrack>, SpotifyCatalogError>>>,
    tracks: Mutex<HashMap<String, CreatorTrack>>,
    get_error: Mutex<Option<SpotifyCatalogError>>,
}

impl SpotifyCatalogPort for FakeCatalog {
    fn search_tracks<'a>(&'a self, _query: &'a str) -> CatalogFuture<'a, Vec<CreatorTrack>> {
        self.search_calls.fetch_add(1, Ordering::SeqCst);
        let result = self.search_result.lock().unwrap().clone();
        Box::pin(async move { result.unwrap_or(Ok(vec![])) })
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

fn search_use_case(catalog: &Arc<FakeCatalog>, ttl: Duration) -> SearchCreatorTracks {
    SearchCreatorTracks::new(
        catalog.clone(),
        Arc::new(TrackCache::new(ttl, 100)),
        ttl,
        100,
    )
}

const TTL: Duration = Duration::from_secs(300);

#[tokio::test]
async fn search_rejects_blank_and_overlong_queries_without_calling_spotify() {
    let catalog = Arc::new(FakeCatalog::default());
    let search = search_use_case(&catalog, TTL);

    for query in ["", "   \t", &"x".repeat(201)] {
        assert!(matches!(
            search.execute(query).await,
            Err(CreatorTrackError::InvalidRequest(_))
        ));
    }
    assert_eq!(catalog.search_calls.load(Ordering::SeqCst), 0);
    assert!(search.execute(&"x".repeat(200)).await.is_ok());
}

#[tokio::test]
async fn search_preserves_native_order_and_caps_at_ten() {
    let catalog = Arc::new(FakeCatalog::default());
    let mut many = vec![track(ID_B, "second-by-id"), track(ID_A, "first-by-id")];
    for i in 0..12 {
        many.push(track(&format!("{:0>22}", i), "filler"));
    }
    *catalog.search_result.lock().unwrap() = Some(Ok(many));

    let results = search_use_case(&catalog, TTL)
        .execute("hello")
        .await
        .unwrap();

    assert_eq!(results.len(), 10);
    assert_eq!(results[0].title, "second-by-id");
    assert_eq!(results[1].title, "first-by-id");
}

#[tokio::test]
async fn search_caches_identical_trimmed_queries_within_ttl() {
    let catalog = Arc::new(FakeCatalog::default());
    *catalog.search_result.lock().unwrap() = Some(Ok(vec![track(ID_A, "One")]));
    let search = search_use_case(&catalog, TTL);

    search.execute("  Hello ").await.unwrap();
    let again = search.execute("hello").await.unwrap();

    assert_eq!(again.len(), 1);
    assert_eq!(catalog.search_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn search_cache_expires_after_ttl() {
    let catalog = Arc::new(FakeCatalog::default());
    let search = search_use_case(&catalog, Duration::from_millis(20));

    search.execute("hello").await.unwrap();
    tokio::time::sleep(Duration::from_millis(40)).await;
    search.execute("hello").await.unwrap();

    assert_eq!(catalog.search_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn search_errors_are_mapped_and_not_cached() {
    let catalog = Arc::new(FakeCatalog::default());
    let search = search_use_case(&catalog, TTL);

    *catalog.search_result.lock().unwrap() = Some(Err(SpotifyCatalogError::RateLimited {
        retry_after_secs: Some(7),
    }));
    assert_eq!(
        search.execute("hello").await,
        Err(CreatorTrackError::RateLimited {
            retry_after_secs: Some(7)
        })
    );

    *catalog.search_result.lock().unwrap() =
        Some(Err(SpotifyCatalogError::Upstream("boom".into())));
    assert_eq!(
        search.execute("hello").await,
        Err(CreatorTrackError::Upstream("boom".into()))
    );
    assert_eq!(catalog.search_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn resolve_rejects_malformed_ids_without_calling_spotify() {
    let catalog = Arc::new(FakeCatalog::default());
    let resolve = ResolveCreatorTrack::new(catalog.clone(), Arc::new(TrackCache::default()));

    for id in ["short", "4uLU6hMCjMI75M1A2tKUQ!", "4uLU6hMCjMI75M1A2tKUQCX"] {
        assert!(matches!(
            resolve.execute(id).await,
            Err(CreatorTrackError::InvalidRequest(_))
        ));
    }
    assert_eq!(catalog.get_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn resolve_returns_track_then_serves_it_from_cache() {
    let catalog = Arc::new(FakeCatalog::default());
    catalog
        .tracks
        .lock()
        .unwrap()
        .insert(ID_A.to_string(), track(ID_A, "One"));
    let resolve = ResolveCreatorTrack::new(catalog.clone(), Arc::new(TrackCache::default()));

    assert_eq!(resolve.execute(ID_A).await.unwrap().title, "One");
    assert_eq!(resolve.execute(ID_A).await.unwrap().title, "One");
    assert_eq!(catalog.get_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn resolve_reuses_tracks_seen_in_search_results() {
    let catalog = Arc::new(FakeCatalog::default());
    *catalog.search_result.lock().unwrap() = Some(Ok(vec![track(ID_A, "One")]));
    let cache = Arc::new(TrackCache::default());
    let search = SearchCreatorTracks::with_defaults(catalog.clone(), cache.clone());
    let resolve = ResolveCreatorTrack::new(catalog.clone(), cache);

    search.execute("one").await.unwrap();
    assert_eq!(resolve.execute(ID_A).await.unwrap().title, "One");
    assert_eq!(catalog.get_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn resolve_maps_missing_track_to_not_found_and_upstream_errors() {
    let catalog = Arc::new(FakeCatalog::default());
    let resolve = ResolveCreatorTrack::new(catalog.clone(), Arc::new(TrackCache::default()));

    assert_eq!(
        resolve.execute(ID_B).await,
        Err(CreatorTrackError::NotFound)
    );

    *catalog.get_error.lock().unwrap() = Some(SpotifyCatalogError::RateLimited {
        retry_after_secs: None,
    });
    assert_eq!(
        resolve.execute(ID_B).await,
        Err(CreatorTrackError::RateLimited {
            retry_after_secs: None
        })
    );

    *catalog.get_error.lock().unwrap() = Some(SpotifyCatalogError::Upstream("502".into()));
    assert_eq!(
        resolve.execute(ID_B).await,
        Err(CreatorTrackError::Upstream("502".into()))
    );
}
