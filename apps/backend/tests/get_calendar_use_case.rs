mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration as StdDuration;

use chrono::{Duration, NaiveDate, TimeZone, Utc};
use tokio::sync::Notify;
use uuid::Uuid;

use common::{EmptyCatalog, FixedClock, InMemoryCalendarRepository};
use spotify_adviento::application::calendar::{
    CalendarRepository, GetCalendarByShareLink, GetCalendarError,
};
use spotify_adviento::application::creator_tracks::{
    CatalogFuture, CreatorTrack, SpotifyCatalogError, SpotifyCatalogPort,
};
use spotify_adviento::domain::calendar::{
    CalendarDayView, CalendarTimezone, CalendarTitle, ShareLink, SpotifyTrackId, StoredCalendar,
    StoredCalendarDay, Track,
};

fn sample_track(id: &str, title: &str, artist: &str, is_available: bool) -> Track {
    Track {
        spotify_track_id: SpotifyTrackId::parse(id).expect("valid track id"),
        title: title.to_string(),
        artist: artist.to_string(),
        cover_url: format!("https://i.scdn.co/image/{id}"),
        is_available,
    }
}

fn sample_calendar(
    share_link: &str,
    timezone: &str,
    days: Vec<StoredCalendarDay>,
) -> StoredCalendar {
    let start_date = days.iter().map(|d| d.date).min().unwrap();
    let end_date = days.iter().map(|d| d.date).max().unwrap();

    StoredCalendar {
        id: Uuid::new_v4(),
        share_link: ShareLink::parse(share_link).expect("valid share link"),
        title: CalendarTitle::parse_or_default(Some("Winter Countdown")).expect("valid title"),
        timezone: CalendarTimezone::parse(timezone).expect("valid timezone"),
        start_date,
        end_date,
        days,
    }
}

#[tokio::test]
async fn get_calendar_evaluates_unlock_states_across_iana_midnight_transition() {
    let share_link = "AbCdEfGhIjKlMnOpQrStUv";
    let discovered_at = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();

    let synced_at = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();

    // Intentionally stored out of order to verify ascending sort by date on read.
    let calendar = sample_calendar(
        share_link,
        "Europe/Madrid",
        vec![
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 3).unwrap(),
                track: sample_track(
                    "3n3Ppam7vgaVa1iaRUc9Lp",
                    "Future Track",
                    "Future Artist",
                    true,
                ),
                discovered_at: None,
                metadata_synced_at: synced_at,
            },
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
                track: sample_track("4cOdK2wGLETKBW3PvgPWqT", "Day One", "Artist One", true),
                discovered_at: Some(discovered_at),
                metadata_synced_at: synced_at,
            },
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 2).unwrap(),
                track: sample_track("7qiZfU4dY1lWllzX7mPBI3", "Day Two", "Artist Two", true),
                discovered_at: None,
                metadata_synced_at: synced_at,
            },
        ],
    );

    let repo = Arc::new(InMemoryCalendarRepository::with_calendars(vec![calendar]));

    // 2026-12-01 22:59:59 UTC is 2026-12-01 23:59:59 CET in Europe/Madrid (still Dec 1).
    let before_midnight = GetCalendarByShareLink::new(
        repo.clone(),
        Arc::new(EmptyCatalog),
        Arc::new(FixedClock {
            now: Utc.with_ymd_and_hms(2026, 12, 1, 22, 59, 59).unwrap(),
        }),
    );

    let view_before = before_midnight
        .execute(share_link)
        .await
        .expect("calendar should resolve");

    assert_eq!(view_before.title, "Winter Countdown");
    assert_eq!(view_before.timezone, "Europe/Madrid");
    assert_eq!(
        view_before.current_date,
        NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()
    );
    assert_eq!(view_before.days.len(), 3);
    assert!(matches!(
        &view_before.days[0],
        CalendarDayView::Discovered { date, track }
            if *date == NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()
                && track.title == "Day One"
                && track.spotify_uri() == "spotify:track:4cOdK2wGLETKBW3PvgPWqT"
                && track.spotify_url() == "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT"
    ));
    assert_eq!(
        view_before.days[1],
        CalendarDayView::Locked {
            date: NaiveDate::from_ymd_opt(2026, 12, 2).unwrap()
        }
    );
    assert_eq!(
        view_before.days[2],
        CalendarDayView::Locked {
            date: NaiveDate::from_ymd_opt(2026, 12, 3).unwrap()
        }
    );

    // One second later: 2026-12-01 23:00:00 UTC is 2026-12-02 00:00:00 CET in Europe/Madrid.
    let at_midnight = GetCalendarByShareLink::new(
        repo,
        Arc::new(EmptyCatalog),
        Arc::new(FixedClock {
            now: Utc.with_ymd_and_hms(2026, 12, 1, 23, 0, 0).unwrap(),
        }),
    );

    let view_at = at_midnight
        .execute(share_link)
        .await
        .expect("calendar should resolve");

    assert_eq!(
        view_at.current_date,
        NaiveDate::from_ymd_opt(2026, 12, 2).unwrap()
    );
    assert_eq!(
        view_at.days[1],
        CalendarDayView::Available {
            date: NaiveDate::from_ymd_opt(2026, 12, 2).unwrap()
        }
    );
    assert_eq!(
        view_at.days[2],
        CalendarDayView::Locked {
            date: NaiveDate::from_ymd_opt(2026, 12, 3).unwrap()
        }
    );
}

#[tokio::test]
async fn get_calendar_marks_past_and_present_days_available_for_past_start_date() {
    let share_link = "PastRangeShareLink1234";
    let synced_at = Utc.with_ymd_and_hms(2026, 11, 28, 12, 0, 0).unwrap();
    let calendar = sample_calendar(
        share_link,
        "America/New_York",
        vec![
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 11, 29).unwrap(),
                track: sample_track("1111111111111111111111", "Past Track", "Artist A", true),
                discovered_at: None,
                metadata_synced_at: synced_at,
            },
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 11, 30).unwrap(),
                track: sample_track("2222222222222222222222", "Today Track", "Artist B", true),
                discovered_at: None,
                metadata_synced_at: synced_at,
            },
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
                track: sample_track("3333333333333333333333", "Tomorrow Track", "Artist C", true),
                discovered_at: None,
                metadata_synced_at: synced_at,
            },
        ],
    );

    let repo = Arc::new(InMemoryCalendarRepository::with_calendars(vec![calendar]));
    // 2026-12-01 04:30:00 UTC is 2026-11-30 23:30:00 EST in America/New_York.
    let use_case = GetCalendarByShareLink::new(
        repo,
        Arc::new(EmptyCatalog),
        Arc::new(FixedClock {
            now: Utc.with_ymd_and_hms(2026, 12, 1, 4, 30, 0).unwrap(),
        }),
    );

    let view = use_case
        .execute(share_link)
        .await
        .expect("calendar should resolve");

    assert_eq!(
        view.current_date,
        NaiveDate::from_ymd_opt(2026, 11, 30).unwrap()
    );
    assert_eq!(
        view.days,
        vec![
            CalendarDayView::Available {
                date: NaiveDate::from_ymd_opt(2026, 11, 29).unwrap(),
            },
            CalendarDayView::Available {
                date: NaiveDate::from_ymd_opt(2026, 11, 30).unwrap(),
            },
            CalendarDayView::Locked {
                date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
            },
        ]
    );
}

#[tokio::test]
async fn get_calendar_returns_uniform_not_found_for_unknown_or_malformed_share_links() {
    let repo = Arc::new(InMemoryCalendarRepository::with_calendars(vec![]));
    let use_case = GetCalendarByShareLink::new(
        repo,
        Arc::new(EmptyCatalog),
        Arc::new(FixedClock {
            now: Utc.with_ymd_and_hms(2026, 12, 1, 12, 0, 0).unwrap(),
        }),
    );

    for raw in [
        "AbCdEfGhIjKlMnOpQrStUv",  // valid syntax, unknown
        "too-short",               // malformed length
        "invalid!chars@in#token",  // malformed chars (22 chars)
        "AbCdEfGhIjKlMnOpQrStUvX", // 23 chars
    ] {
        let err = use_case
            .execute(raw)
            .await
            .expect_err("expected NotFound error");
        assert_eq!(err, GetCalendarError::NotFound, "for raw share link: {raw}");
    }
}

struct GatedScriptedCatalog {
    responses: Mutex<HashMap<String, Result<Option<CreatorTrack>, SpotifyCatalogError>>>,
    called_ids: Mutex<Vec<String>>,
    on_call: Notify,
    release_gate: Option<Arc<Notify>>,
    on_finish: Notify,
}

impl GatedScriptedCatalog {
    fn new(
        responses: HashMap<String, Result<Option<CreatorTrack>, SpotifyCatalogError>>,
        release_gate: Option<Arc<Notify>>,
    ) -> Self {
        Self {
            responses: Mutex::new(responses),
            called_ids: Mutex::new(Vec::new()),
            on_call: Notify::new(),
            release_gate,
            on_finish: Notify::new(),
        }
    }

    fn called_ids(&self) -> Vec<String> {
        self.called_ids.lock().unwrap().clone()
    }
}

impl SpotifyCatalogPort for GatedScriptedCatalog {
    fn search_tracks<'a>(&'a self, _query: &'a str) -> CatalogFuture<'a, Vec<CreatorTrack>> {
        Box::pin(async { Ok(vec![]) })
    }

    fn get_track<'a>(&'a self, id: &'a SpotifyTrackId) -> CatalogFuture<'a, Option<CreatorTrack>> {
        let key = id.as_str().to_string();
        Box::pin(async move {
            self.called_ids.lock().unwrap().push(key.clone());
            self.on_call.notify_waiters();
            if let Some(gate) = &self.release_gate {
                gate.notified().await;
            }
            let response = self
                .responses
                .lock()
                .unwrap()
                .get(&key)
                .cloned()
                .unwrap_or(Ok(None));
            self.on_finish.notify_waiters();
            response
        })
    }
}

async fn wait_until<F>(mut condition: F)
where
    F: FnMut() -> bool,
{
    for _ in 0..100 {
        if condition() {
            return;
        }
        tokio::time::sleep(StdDuration::from_millis(10)).await;
    }
    panic!("timed out waiting for background revalidation condition");
}

#[tokio::test]
async fn get_calendar_returns_immediately_without_blocking_and_refreshes_stale_discovered_track_on_200()
 {
    let share_link = "Reval200ShareLink12345";
    let now = Utc.with_ymd_and_hms(2026, 12, 10, 12, 0, 0).unwrap();
    let discovered_at = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
    let stale_synced_at = now - Duration::hours(24) - Duration::seconds(1);
    let fresh_synced_at = now - Duration::hours(24);

    let stale_id = "4cOdK2wGLETKBW3PvgPWqT";
    let fresh_id = "7qiZfU4dY1lWllzX7mPBI3";
    let available_stale_id = "3n3Ppam7vgaVa1iaRUc9Lp";
    let locked_stale_id = "1111111111111111111111";

    let calendar = sample_calendar(
        share_link,
        "UTC",
        vec![
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
                track: sample_track(stale_id, "Old Title", "Old Artist", false),
                discovered_at: Some(discovered_at),
                metadata_synced_at: stale_synced_at,
            },
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 2).unwrap(),
                track: sample_track(fresh_id, "Fresh Title", "Fresh Artist", true),
                discovered_at: Some(discovered_at),
                metadata_synced_at: fresh_synced_at,
            },
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 10).unwrap(),
                track: sample_track(available_stale_id, "Avail Track", "Artist", true),
                discovered_at: None,
                metadata_synced_at: stale_synced_at,
            },
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 12).unwrap(),
                track: sample_track(locked_stale_id, "Locked Track", "Artist", true),
                discovered_at: None,
                metadata_synced_at: stale_synced_at,
            },
        ],
    );

    let repo = Arc::new(InMemoryCalendarRepository::with_calendars(vec![calendar]));
    let gate = Arc::new(Notify::new());
    let mut responses = HashMap::new();
    responses.insert(
        stale_id.to_string(),
        Ok(Some(CreatorTrack {
            spotify_track_id: SpotifyTrackId::parse(stale_id).unwrap(),
            title: "Updated Title".to_string(),
            artist: "Updated Artist".to_string(),
            album: "Updated Album".to_string(),
            cover_url: "https://i.scdn.co/image/updated-cover".to_string(),
        })),
    );
    let catalog = Arc::new(GatedScriptedCatalog::new(
        responses,
        Some(Arc::clone(&gate)),
    ));

    let use_case =
        GetCalendarByShareLink::new(repo.clone(), catalog.clone(), Arc::new(FixedClock { now }));

    // Must return immediately even while the gated catalog call is still blocked.
    let first_view =
        tokio::time::timeout(StdDuration::from_millis(200), use_case.execute(share_link))
            .await
            .expect("GET calendar must not block on outbound Spotify request")
            .expect("calendar should resolve");

    assert!(matches!(
        &first_view.days[0],
        CalendarDayView::Discovered { track, .. }
            if track.title == "Old Title" && !track.is_available
    ));

    // Wait for background task to invoke catalog.get_track, then release gate.
    wait_until(|| !catalog.called_ids().is_empty()).await;
    gate.notify_waiters();

    // Wait until repository reflects refreshed metadata.
    let share_link_vo = ShareLink::parse(share_link).unwrap();
    for _ in 0..100 {
        let stored = repo
            .find_by_share_link(&share_link_vo)
            .await
            .unwrap()
            .unwrap();
        if stored.days[0].track.title == "Updated Title" {
            break;
        }
        tokio::time::sleep(StdDuration::from_millis(10)).await;
    }

    let refreshed_view = use_case
        .execute(share_link)
        .await
        .expect("calendar should resolve after refresh");

    assert!(matches!(
        &refreshed_view.days[0],
        CalendarDayView::Discovered { track, .. }
            if track.title == "Updated Title"
                && track.artist == "Updated Artist"
                && track.cover_url == "https://i.scdn.co/image/updated-cover"
                && track.is_available
    ));

    // Only the single stale discovered track should have been queried (never fresh, available, or locked),
    // and the second read should not trigger another refresh because metadata_synced_at is now fresh.
    tokio::time::sleep(StdDuration::from_millis(30)).await;
    assert_eq!(catalog.called_ids(), vec![stale_id.to_string()]);
}

#[tokio::test]
async fn get_calendar_marks_track_unavailable_on_404_while_retaining_cached_metadata() {
    let share_link = "Reval404ShareLink12345";
    let now = Utc.with_ymd_and_hms(2026, 12, 10, 12, 0, 0).unwrap();
    let discovered_at = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
    let stale_synced_at = now - Duration::hours(25);
    let track_id = "4cOdK2wGLETKBW3PvgPWqT";

    let calendar = sample_calendar(
        share_link,
        "UTC",
        vec![StoredCalendarDay {
            date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
            track: sample_track(track_id, "Removed Song", "Original Artist", true),
            discovered_at: Some(discovered_at),
            metadata_synced_at: stale_synced_at,
        }],
    );

    let repo = Arc::new(InMemoryCalendarRepository::with_calendars(vec![calendar]));
    let mut responses = HashMap::new();
    responses.insert(track_id.to_string(), Ok(None));
    let catalog = Arc::new(GatedScriptedCatalog::new(responses, None));

    let use_case =
        GetCalendarByShareLink::new(repo.clone(), catalog.clone(), Arc::new(FixedClock { now }));

    let first_view = use_case
        .execute(share_link)
        .await
        .expect("calendar should resolve");
    assert!(matches!(
        &first_view.days[0],
        CalendarDayView::Discovered { track, .. } if track.is_available
    ));

    let share_link_vo = ShareLink::parse(share_link).unwrap();
    for _ in 0..100 {
        let stored = repo
            .find_by_share_link(&share_link_vo)
            .await
            .unwrap()
            .unwrap();
        if !stored.days[0].track.is_available {
            break;
        }
        tokio::time::sleep(StdDuration::from_millis(10)).await;
    }

    let stored = repo
        .find_by_share_link(&share_link_vo)
        .await
        .unwrap()
        .unwrap();
    assert!(!stored.days[0].track.is_available);
    assert_eq!(stored.days[0].track.title, "Removed Song");
    assert_eq!(stored.days[0].track.artist, "Original Artist");
    assert_eq!(
        stored.days[0].track.cover_url,
        format!("https://i.scdn.co/image/{track_id}")
    );
    assert_eq!(stored.days[0].metadata_synced_at, now);
}

#[tokio::test]
async fn get_calendar_preserves_cached_metadata_and_sync_time_on_transient_429_and_5xx() {
    let share_link = "RevalErrShareLink12345";
    let now = Utc.with_ymd_and_hms(2026, 12, 10, 12, 0, 0).unwrap();
    let discovered_at = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
    let stale_synced_at = now - Duration::hours(30);
    let track_429 = "4cOdK2wGLETKBW3PvgPWqT";
    let track_503 = "7qiZfU4dY1lWllzX7mPBI3";

    let calendar = sample_calendar(
        share_link,
        "UTC",
        vec![
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
                track: sample_track(track_429, "Rate Limited Track", "Artist 429", true),
                discovered_at: Some(discovered_at),
                metadata_synced_at: stale_synced_at,
            },
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 2).unwrap(),
                track: sample_track(track_503, "Upstream Error Track", "Artist 503", true),
                discovered_at: Some(discovered_at),
                metadata_synced_at: stale_synced_at,
            },
        ],
    );

    let repo = Arc::new(InMemoryCalendarRepository::with_calendars(vec![calendar]));
    let mut responses = HashMap::new();
    responses.insert(
        track_429.to_string(),
        Err(SpotifyCatalogError::RateLimited {
            retry_after_secs: Some(30),
        }),
    );
    responses.insert(
        track_503.to_string(),
        Err(SpotifyCatalogError::Upstream(
            "Spotify responded with status 503 Service Unavailable".to_string(),
        )),
    );
    let catalog = Arc::new(GatedScriptedCatalog::new(responses, None));

    let use_case =
        GetCalendarByShareLink::new(repo.clone(), catalog.clone(), Arc::new(FixedClock { now }));

    let _ = use_case
        .execute(share_link)
        .await
        .expect("calendar should resolve");

    wait_until(|| catalog.called_ids().len() == 2).await;
    tokio::time::sleep(StdDuration::from_millis(30)).await;

    let share_link_vo = ShareLink::parse(share_link).unwrap();
    let stored = repo
        .find_by_share_link(&share_link_vo)
        .await
        .unwrap()
        .unwrap();

    assert_eq!(stored.days[0].track.title, "Rate Limited Track");
    assert_eq!(stored.days[0].track.artist, "Artist 429");
    assert!(stored.days[0].track.is_available);
    assert_eq!(stored.days[0].metadata_synced_at, stale_synced_at);

    assert_eq!(stored.days[1].track.title, "Upstream Error Track");
    assert_eq!(stored.days[1].track.artist, "Artist 503");
    assert!(stored.days[1].track.is_available);
    assert_eq!(stored.days[1].metadata_synced_at, stale_synced_at);
}
