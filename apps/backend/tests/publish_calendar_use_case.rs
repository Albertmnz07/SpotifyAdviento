mod common;

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use chrono::{NaiveDate, TimeZone, Utc};

use common::{FixedClock, InMemoryCalendarRepository};
use spotify_adviento::application::calendar::{
    CalendarRepository, PublishCalendar, PublishCalendarDayInput, PublishCalendarError,
    PublishCalendarInput, ShareTokenGenerator,
};
use spotify_adviento::application::clock::Clock;
use spotify_adviento::application::creator_tracks::{
    CatalogFuture, CreatorTrack, SpotifyCatalogError, SpotifyCatalogPort, TrackCache,
};
use spotify_adviento::domain::calendar::{ShareLink, SpotifyTrackId};

const TOKEN_FIXED: &str = "AbCdEfGhIjKlMnOpQrStUv";
const TRACK_A: &str = "4uLU6hMCjMI75M1A2tKUQC";
const TRACK_B: &str = "11dFghVXANMlKmJXsNCbNl";
const TRACK_MISSING: &str = "9999999999999999999999";

struct FixedTokenGenerator(String);

impl ShareTokenGenerator for FixedTokenGenerator {
    fn generate(&self) -> ShareLink {
        ShareLink::parse(&self.0).expect("test token must be valid 22-char base64url")
    }
}

fn creator_track(id: &str, title: &str, artist: &str) -> CreatorTrack {
    CreatorTrack {
        spotify_track_id: SpotifyTrackId::parse(id).unwrap(),
        title: title.to_string(),
        artist: artist.to_string(),
        album: "Test Album".to_string(),
        cover_url: format!("https://i.scdn.co/image/{id}"),
    }
}

#[derive(Default)]
struct ScriptedCatalog {
    tracks: Mutex<HashMap<String, CreatorTrack>>,
    get_calls: AtomicUsize,
    get_error: Mutex<Option<SpotifyCatalogError>>,
}

impl ScriptedCatalog {
    fn with_tracks(items: Vec<CreatorTrack>) -> Self {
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

impl SpotifyCatalogPort for ScriptedCatalog {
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

fn build_use_case(
    repo: Arc<InMemoryCalendarRepository>,
    catalog: Arc<ScriptedCatalog>,
    cache: Arc<TrackCache>,
) -> PublishCalendar {
    let clock: Arc<dyn Clock> = Arc::new(FixedClock {
        now: Utc.with_ymd_and_hms(2026, 12, 1, 10, 0, 0).unwrap(),
    });
    let tokens: Arc<dyn ShareTokenGenerator> =
        Arc::new(FixedTokenGenerator(TOKEN_FIXED.to_string()));
    PublishCalendar::new(repo, catalog, cache, clock, tokens)
}

#[tokio::test]
async fn publish_applies_default_title_and_timezone_and_persists_sorted_days() {
    let repo = Arc::new(InMemoryCalendarRepository::empty());
    let catalog = Arc::new(ScriptedCatalog::with_tracks(vec![
        creator_track(TRACK_A, "Song A", "Artist A"),
        creator_track(TRACK_B, "Song B", "Artist B"),
    ]));
    let cache = Arc::new(TrackCache::default());
    let use_case = build_use_case(Arc::clone(&repo), Arc::clone(&catalog), Arc::clone(&cache));

    // Provide days out of order and blank title + omitted timezone.
    let share_link = use_case
        .execute(PublishCalendarInput {
            title: Some("   ".to_string()),
            timezone: None,
            start_date: "2026-12-31".to_string(),
            end_date: "2027-01-01".to_string(),
            days: vec![
                PublishCalendarDayInput {
                    date: "2027-01-01".to_string(),
                    spotify_track_id: TRACK_B.to_string(),
                },
                PublishCalendarDayInput {
                    date: "2026-12-31".to_string(),
                    spotify_track_id: TRACK_A.to_string(),
                },
            ],
        })
        .await
        .expect("cross-year publish with defaults should succeed");

    assert_eq!(share_link.as_str(), TOKEN_FIXED);

    let saved = repo
        .find_by_share_link(&share_link)
        .await
        .unwrap()
        .expect("calendar must be persisted");
    assert_eq!(saved.title.as_str(), "Spotify Advent");
    assert_eq!(saved.timezone.as_str(), "Europe/Madrid");
    assert_eq!(
        saved.start_date,
        NaiveDate::from_ymd_opt(2026, 12, 31).unwrap()
    );
    assert_eq!(saved.end_date, NaiveDate::from_ymd_opt(2027, 1, 1).unwrap());
    assert_eq!(saved.days.len(), 2);
    assert_eq!(
        saved.days[0].date,
        NaiveDate::from_ymd_opt(2026, 12, 31).unwrap()
    );
    assert_eq!(saved.days[0].track.title, "Song A");
    assert_eq!(saved.days[0].discovered_at, None);
    assert_eq!(
        saved.days[1].date,
        NaiveDate::from_ymd_opt(2027, 1, 1).unwrap()
    );
    assert_eq!(saved.days[1].track.title, "Song B");
    assert_eq!(saved.days[1].discovered_at, None);
    assert_eq!(catalog.get_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn publish_trims_custom_title_accepts_31_days_and_allows_duplicate_tracks_using_cache() {
    let repo = Arc::new(InMemoryCalendarRepository::empty());
    let track_a = creator_track(TRACK_A, "Cached Song", "Cached Artist");
    let catalog = Arc::new(ScriptedCatalog::with_tracks(vec![creator_track(
        TRACK_B,
        "Fetched Song",
        "Fetched Artist",
    )]));
    let cache = Arc::new(TrackCache::default());
    // Pre-populate TRACK_A in cache (simulating prior Creator search/lookup).
    cache.put(&track_a);

    let use_case = build_use_case(Arc::clone(&repo), Arc::clone(&catalog), Arc::clone(&cache));

    let start = NaiveDate::from_ymd_opt(2026, 3, 15).unwrap();
    let days: Vec<PublishCalendarDayInput> = (0..31)
        .map(|offset| PublishCalendarDayInput {
            date: (start + chrono::Days::new(offset))
                .format("%Y-%m-%d")
                .to_string(),
            spotify_track_id: if offset % 2 == 0 {
                TRACK_A.to_string()
            } else {
                TRACK_B.to_string()
            },
        })
        .collect();

    let share_link = use_case
        .execute(PublishCalendarInput {
            title: Some("  Spring Countdown  ".to_string()),
            timezone: Some("America/New_York".to_string()),
            start_date: "2026-03-15".to_string(),
            end_date: "2026-04-14".to_string(),
            days,
        })
        .await
        .expect("31-day cross-month publish with duplicate tracks should succeed");

    let saved = repo
        .find_by_share_link(&share_link)
        .await
        .unwrap()
        .expect("calendar must be persisted");
    assert_eq!(saved.title.as_str(), "Spring Countdown");
    assert_eq!(saved.timezone.as_str(), "America/New_York");
    assert_eq!(saved.days.len(), 31);
    assert_eq!(saved.days[0].track.title, "Cached Song");
    assert_eq!(saved.days[1].track.title, "Fetched Song");
    // TRACK_A was served from cache; TRACK_B was fetched exactly once despite appearing 15 times.
    assert_eq!(catalog.get_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn publish_rejects_invalid_title_timezone_and_date_range_boundaries() {
    let repo = Arc::new(InMemoryCalendarRepository::empty());
    let catalog = Arc::new(ScriptedCatalog::with_tracks(vec![creator_track(
        TRACK_A, "Song A", "Artist A",
    )]));
    let cache = Arc::new(TrackCache::default());
    let use_case = build_use_case(Arc::clone(&repo), Arc::clone(&catalog), Arc::clone(&cache));

    // 1. Title > 80 trimmed chars
    let err = use_case
        .execute(PublishCalendarInput {
            title: Some("a".repeat(81)),
            timezone: None,
            start_date: "2026-12-01".to_string(),
            end_date: "2026-12-01".to_string(),
            days: vec![PublishCalendarDayInput {
                date: "2026-12-01".to_string(),
                spotify_track_id: TRACK_A.to_string(),
            }],
        })
        .await
        .unwrap_err();
    assert!(matches!(err, PublishCalendarError::ValidationFailed(_)));

    // 2. Invalid IANA timezone
    let err = use_case
        .execute(PublishCalendarInput {
            title: None,
            timezone: Some("Mars/Olympus".to_string()),
            start_date: "2026-12-01".to_string(),
            end_date: "2026-12-01".to_string(),
            days: vec![PublishCalendarDayInput {
                date: "2026-12-01".to_string(),
                spotify_track_id: TRACK_A.to_string(),
            }],
        })
        .await
        .unwrap_err();
    assert!(matches!(err, PublishCalendarError::ValidationFailed(_)));

    // 3. end_date < start_date
    let err = use_case
        .execute(PublishCalendarInput {
            title: None,
            timezone: None,
            start_date: "2026-12-05".to_string(),
            end_date: "2026-12-04".to_string(),
            days: vec![PublishCalendarDayInput {
                date: "2026-12-05".to_string(),
                spotify_track_id: TRACK_A.to_string(),
            }],
        })
        .await
        .unwrap_err();
    assert!(matches!(err, PublishCalendarError::ValidationFailed(_)));

    // 4. 32-day span rejected
    let start = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
    let days_32: Vec<PublishCalendarDayInput> = (0..32)
        .map(|offset| PublishCalendarDayInput {
            date: (start + chrono::Days::new(offset))
                .format("%Y-%m-%d")
                .to_string(),
            spotify_track_id: TRACK_A.to_string(),
        })
        .collect();
    let err = use_case
        .execute(PublishCalendarInput {
            title: None,
            timezone: None,
            start_date: "2026-12-01".to_string(),
            end_date: "2027-01-01".to_string(),
            days: days_32,
        })
        .await
        .unwrap_err();
    assert!(matches!(err, PublishCalendarError::ValidationFailed(_)));

    // 5. Gap in days
    let err = use_case
        .execute(PublishCalendarInput {
            title: None,
            timezone: None,
            start_date: "2026-12-01".to_string(),
            end_date: "2026-12-03".to_string(),
            days: vec![
                PublishCalendarDayInput {
                    date: "2026-12-01".to_string(),
                    spotify_track_id: TRACK_A.to_string(),
                },
                PublishCalendarDayInput {
                    date: "2026-12-03".to_string(),
                    spotify_track_id: TRACK_A.to_string(),
                },
            ],
        })
        .await
        .unwrap_err();
    assert!(matches!(err, PublishCalendarError::ValidationFailed(_)));

    // 6. Duplicate date in days
    let err = use_case
        .execute(PublishCalendarInput {
            title: None,
            timezone: None,
            start_date: "2026-12-01".to_string(),
            end_date: "2026-12-02".to_string(),
            days: vec![
                PublishCalendarDayInput {
                    date: "2026-12-01".to_string(),
                    spotify_track_id: TRACK_A.to_string(),
                },
                PublishCalendarDayInput {
                    date: "2026-12-01".to_string(),
                    spotify_track_id: TRACK_A.to_string(),
                },
            ],
        })
        .await
        .unwrap_err();
    assert!(matches!(err, PublishCalendarError::ValidationFailed(_)));

    // 7. Malformed spotify_track_id
    let err = use_case
        .execute(PublishCalendarInput {
            title: None,
            timezone: None,
            start_date: "2026-12-01".to_string(),
            end_date: "2026-12-01".to_string(),
            days: vec![PublishCalendarDayInput {
                date: "2026-12-01".to_string(),
                spotify_track_id: "not-a-valid-id".to_string(),
            }],
        })
        .await
        .unwrap_err();
    assert!(matches!(err, PublishCalendarError::ValidationFailed(_)));

    // None of the invalid attempts should have touched Spotify or persistence.
    assert_eq!(catalog.get_calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        repo.find_by_share_link(&ShareLink::parse(TOKEN_FIXED).unwrap())
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn publish_fails_atomically_on_unresolvable_track_or_upstream_error() {
    let repo = Arc::new(InMemoryCalendarRepository::empty());
    let catalog = Arc::new(ScriptedCatalog::with_tracks(vec![creator_track(
        TRACK_A, "Song A", "Artist A",
    )]));
    let cache = Arc::new(TrackCache::default());
    let use_case = build_use_case(Arc::clone(&repo), Arc::clone(&catalog), Arc::clone(&cache));

    let err = use_case
        .execute(PublishCalendarInput {
            title: Some("Broken Mix".to_string()),
            timezone: None,
            start_date: "2026-12-01".to_string(),
            end_date: "2026-12-02".to_string(),
            days: vec![
                PublishCalendarDayInput {
                    date: "2026-12-01".to_string(),
                    spotify_track_id: TRACK_A.to_string(),
                },
                PublishCalendarDayInput {
                    date: "2026-12-02".to_string(),
                    spotify_track_id: TRACK_MISSING.to_string(),
                },
            ],
        })
        .await
        .unwrap_err();
    assert!(matches!(err, PublishCalendarError::TrackUnresolvable(_)));
    assert_eq!(
        repo.find_by_share_link(&ShareLink::parse(TOKEN_FIXED).unwrap())
            .await
            .unwrap(),
        None,
        "no partial calendar may be persisted when a track is unresolvable"
    );

    // Rate-limit upstream error propagates cleanly without persisting.
    *catalog.get_error.lock().unwrap() = Some(SpotifyCatalogError::RateLimited {
        retry_after_secs: Some(30),
    });
    let err = use_case
        .execute(PublishCalendarInput {
            title: None,
            timezone: None,
            start_date: "2026-12-01".to_string(),
            end_date: "2026-12-01".to_string(),
            days: vec![PublishCalendarDayInput {
                date: "2026-12-01".to_string(),
                spotify_track_id: TRACK_MISSING.to_string(),
            }],
        })
        .await
        .unwrap_err();
    assert_eq!(
        err,
        PublishCalendarError::RateLimited {
            retry_after_secs: Some(30)
        }
    );

    // Upstream 5xx error propagates cleanly without persisting.
    *catalog.get_error.lock().unwrap() = Some(SpotifyCatalogError::Upstream("timeout".to_string()));
    let err = use_case
        .execute(PublishCalendarInput {
            title: None,
            timezone: None,
            start_date: "2026-12-01".to_string(),
            end_date: "2026-12-01".to_string(),
            days: vec![PublishCalendarDayInput {
                date: "2026-12-01".to_string(),
                spotify_track_id: TRACK_MISSING.to_string(),
            }],
        })
        .await
        .unwrap_err();
    assert!(matches!(err, PublishCalendarError::SpotifyUpstream(_)));
}
