mod common;

use std::sync::Arc;

use chrono::{NaiveDate, TimeZone, Utc};
use uuid::Uuid;

use common::{EmptyCatalog, FixedClock, InMemoryCalendarRepository};
use spotify_adviento::application::calendar::{
    DiscoverCalendarDay, DiscoverCalendarDayError, GetCalendarByShareLink,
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
async fn discover_calendar_day_allows_out_of_order_discovery_and_persists_across_reads() {
    let share_link = "AbCdEfGhIjKlMnOpQrStUv";
    let synced_at = Utc.with_ymd_and_hms(2026, 12, 1, 8, 0, 0).unwrap();
    let calendar = sample_calendar(
        share_link,
        "Europe/Madrid",
        vec![
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
                track: sample_track("4cOdK2wGLETKBW3PvgPWqT", "Day One", "Artist One", true),
                discovered_at: None,
                metadata_synced_at: synced_at,
            },
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 2).unwrap(),
                track: sample_track("7qiZfU4dY1lWllzX7mPBI3", "Day Two", "Artist Two", true),
                discovered_at: None,
                metadata_synced_at: synced_at,
            },
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 3).unwrap(),
                track: sample_track("3n3Ppam7vgaVa1iaRUc9Lp", "Day Three", "Artist Three", true),
                discovered_at: None,
                metadata_synced_at: synced_at,
            },
        ],
    );

    let repo = Arc::new(InMemoryCalendarRepository::with_calendars(vec![calendar]));
    // 2026-12-02 10:00:00 UTC is 2026-12-02 11:00:00 CET in Europe/Madrid.
    // Both Dec 1 and Dec 2 are available; Dec 3 is locked.
    let clock = Arc::new(FixedClock {
        now: Utc.with_ymd_and_hms(2026, 12, 2, 10, 0, 0).unwrap(),
    });
    let discover = DiscoverCalendarDay::new(repo.clone(), clock.clone());
    let get_calendar = GetCalendarByShareLink::new(repo, Arc::new(EmptyCatalog), clock);

    // Discover Dec 2 first (out of order while Dec 1 is still available).
    let discovered_two = discover
        .execute(share_link, "2026-12-02")
        .await
        .expect("available day should discover");
    assert_eq!(
        discovered_two.date,
        NaiveDate::from_ymd_opt(2026, 12, 2).unwrap()
    );
    assert_eq!(discovered_two.track.title, "Day Two");

    // Subsequent read reflects Dec 2 as discovered and Dec 1 still available.
    let view_after_first = get_calendar
        .execute(share_link)
        .await
        .expect("calendar should load");
    assert_eq!(
        view_after_first.days[0],
        CalendarDayView::Available {
            date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()
        }
    );
    assert!(matches!(
        &view_after_first.days[1],
        CalendarDayView::Discovered { date, track }
            if *date == NaiveDate::from_ymd_opt(2026, 12, 2).unwrap()
                && track.title == "Day Two"
    ));

    // Now discover earlier date Dec 1 out of order.
    let discovered_one = discover
        .execute(share_link, "2026-12-01")
        .await
        .expect("earlier available day should discover out of order");
    assert_eq!(
        discovered_one.date,
        NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()
    );
    assert_eq!(discovered_one.track.title, "Day One");

    // Re-discovering Dec 2 is idempotent.
    let rediscovered_two = discover
        .execute(share_link, "2026-12-02")
        .await
        .expect("already discovered day should succeed idempotently");
    assert_eq!(rediscovered_two, discovered_two);
}

#[tokio::test]
async fn discover_calendar_day_rejects_locked_day_until_iana_timezone_midnight() {
    let share_link = "TimezoneLockShareLink1";
    let synced_at = Utc.with_ymd_and_hms(2026, 12, 1, 8, 0, 0).unwrap();
    let calendar = sample_calendar(
        share_link,
        "Europe/Madrid",
        vec![
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
                track: sample_track("4cOdK2wGLETKBW3PvgPWqT", "Day One", "Artist One", true),
                discovered_at: None,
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

    // 2026-12-01 22:59:59 UTC is 2026-12-01 23:59:59 CET in Europe/Madrid (Dec 2 is still locked).
    let before_midnight = DiscoverCalendarDay::new(
        repo.clone(),
        Arc::new(FixedClock {
            now: Utc.with_ymd_and_hms(2026, 12, 1, 22, 59, 59).unwrap(),
        }),
    );
    let err = before_midnight
        .execute(share_link, "2026-12-02")
        .await
        .expect_err("future day in calendar timezone must be locked");
    assert_eq!(err, DiscoverCalendarDayError::Locked);

    // One second later: 2026-12-01 23:00:00 UTC is 2026-12-02 00:00:00 CET -> unlocked!
    let at_midnight = DiscoverCalendarDay::new(
        repo,
        Arc::new(FixedClock {
            now: Utc.with_ymd_and_hms(2026, 12, 1, 23, 0, 0).unwrap(),
        }),
    );
    let discovered = at_midnight
        .execute(share_link, "2026-12-02")
        .await
        .expect("day should unlock at midnight in calendar timezone");
    assert_eq!(
        discovered.date,
        NaiveDate::from_ymd_opt(2026, 12, 2).unwrap()
    );
    assert_eq!(discovered.track.title, "Day Two");
}

#[tokio::test]
async fn discover_calendar_day_enforces_exact_validation_precedence() {
    let share_link = "PrecedenceShareLink123";
    let synced_at = Utc.with_ymd_and_hms(2026, 12, 1, 8, 0, 0).unwrap();
    let calendar = sample_calendar(
        share_link,
        "UTC",
        vec![StoredCalendarDay {
            date: NaiveDate::from_ymd_opt(2026, 12, 5).unwrap(),
            track: sample_track("4cOdK2wGLETKBW3PvgPWqT", "Day Five", "Artist Five", true),
            discovered_at: None,
            metadata_synced_at: synced_at,
        }],
    );

    let repo = Arc::new(InMemoryCalendarRepository::with_calendars(vec![calendar]));
    let use_case = DiscoverCalendarDay::new(
        repo,
        Arc::new(FixedClock {
            now: Utc.with_ymd_and_hms(2026, 12, 1, 12, 0, 0).unwrap(),
        }),
    );

    // (1) Malformed date wins over malformed/unknown share link.
    for bad_date in ["not-a-date", "2026-12-5", "2026-02-30", "2026-12-05extra"] {
        assert_eq!(
            use_case.execute("malformed-share-link", bad_date).await,
            Err(DiscoverCalendarDayError::InvalidDate),
            "bad date {bad_date} must fail with InvalidDate before share link lookup"
        );
    }

    // (2) Unknown or malformed share link -> NotFound.
    for bad_share_link in ["short", "UnknownValid22CharLink"] {
        assert_eq!(
            use_case.execute(bad_share_link, "2026-12-05").await,
            Err(DiscoverCalendarDayError::NotFound),
            "bad share link {bad_share_link} must fail with NotFound"
        );
    }

    // (3) Date outside [start_date, end_date] -> NotFound (even if in the future).
    for out_of_range in ["2026-12-04", "2026-12-06"] {
        assert_eq!(
            use_case.execute(share_link, out_of_range).await,
            Err(DiscoverCalendarDayError::NotFound),
            "out-of-range date {out_of_range} must fail with NotFound before Locked"
        );
    }

    // (4) In-range future date -> Locked.
    assert_eq!(
        use_case.execute(share_link, "2026-12-05").await,
        Err(DiscoverCalendarDayError::Locked)
    );
}
