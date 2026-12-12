use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use uuid::Uuid;

use spotify_adviento::application::calendar::{
    CalendarRepository, CalendarRepositoryError, GetCalendarByShareLink, GetCalendarError,
};
use spotify_adviento::application::clock::Clock;
use spotify_adviento::domain::calendar::{
    CalendarDayView, CalendarTimezone, CalendarTitle, ShareLink, SpotifyTrackId, StoredCalendar,
    StoredCalendarDay, Track,
};

struct FixedClock {
    now: DateTime<Utc>,
}

impl Clock for FixedClock {
    fn now_utc(&self) -> DateTime<Utc> {
        self.now
    }
}

struct InMemoryCalendarRepository {
    calendars: HashMap<String, StoredCalendar>,
}

impl InMemoryCalendarRepository {
    fn with_calendars(items: Vec<StoredCalendar>) -> Self {
        let calendars = items
            .into_iter()
            .map(|c| (c.share_link.as_str().to_string(), c))
            .collect();
        Self { calendars }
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
        let found = self.calendars.get(share_link.as_str()).cloned();
        Box::pin(async move { Ok(found) })
    }
}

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
            },
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
                track: sample_track("4cOdK2wGLETKBW3PvgPWqT", "Day One", "Artist One", true),
                discovered_at: Some(discovered_at),
            },
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 2).unwrap(),
                track: sample_track("7qiZfU4dY1lWllzX7mPBI3", "Day Two", "Artist Two", true),
                discovered_at: None,
            },
        ],
    );

    let repo = Arc::new(InMemoryCalendarRepository::with_calendars(vec![calendar]));

    // 2026-12-01 22:59:59 UTC is 2026-12-01 23:59:59 CET in Europe/Madrid (still Dec 1).
    let before_midnight = GetCalendarByShareLink::new(
        repo.clone(),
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
    let calendar = sample_calendar(
        share_link,
        "America/New_York",
        vec![
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 11, 29).unwrap(),
                track: sample_track("1111111111111111111111", "Past Track", "Artist A", true),
                discovered_at: None,
            },
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 11, 30).unwrap(),
                track: sample_track("2222222222222222222222", "Today Track", "Artist B", true),
                discovered_at: None,
            },
            StoredCalendarDay {
                date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
                track: sample_track("3333333333333333333333", "Tomorrow Track", "Artist C", true),
                discovered_at: None,
            },
        ],
    );

    let repo = Arc::new(InMemoryCalendarRepository::with_calendars(vec![calendar]));
    // 2026-12-01 04:30:00 UTC is 2026-11-30 23:30:00 EST in America/New_York.
    let use_case = GetCalendarByShareLink::new(
        repo,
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
