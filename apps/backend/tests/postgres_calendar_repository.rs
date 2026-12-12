mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration as StdDuration;

use chrono::{Duration, NaiveDate, TimeZone, Utc};
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

use common::FixedClock;
use spotify_adviento::application::calendar::{
    CalendarRepository, DiscoverCalendarDay, GetCalendarByShareLink,
};
use spotify_adviento::application::clock::Clock;
use spotify_adviento::application::creator_tracks::{
    CatalogFuture, CreatorTrack, SpotifyCatalogError, SpotifyCatalogPort,
};
use spotify_adviento::domain::calendar::{ShareLink, SpotifyTrackId};
use spotify_adviento::infrastructure::postgres::{PostgresCalendarRepository, run_migrations};

fn test_database_url() -> String {
    if dotenvy::dotenv().is_err() {
        let _ = dotenvy::from_filename("../../.env");
    }
    std::env::var("TEST_DATABASE_URL").expect(
        "TEST_DATABASE_URL must be set to run PostgreSQL repository tests against spotify_adviento_test",
    )
}

async fn setup_pool() -> sqlx::PgPool {
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&test_database_url())
        .await
        .expect("failed to connect to TEST_DATABASE_URL");
    run_migrations(&pool)
        .await
        .expect("embedded SQLx migrations should succeed");
    pool
}

fn unique_22_char_id(prefix: &str) -> String {
    let raw = format!("{}{}", prefix, Uuid::new_v4().simple());
    raw.chars().take(22).collect()
}

#[tokio::test]
async fn postgres_repository_loads_calendar_with_days_sorted_ascending_and_returns_none_when_missing()
 {
    let pool = setup_pool().await;
    let repo = PostgresCalendarRepository::new(pool.clone());

    let missing = ShareLink::parse(&unique_22_char_id("miss")).unwrap();
    assert_eq!(
        repo.find_by_share_link(&missing).await.unwrap(),
        None,
        "unknown share link should return None"
    );

    let calendar_id = Uuid::new_v4();
    let share_token = unique_22_char_id("cal");
    let track_1 = unique_22_char_id("trk1");
    let track_2 = unique_22_char_id("trk2");
    let synced_at = Utc.with_ymd_and_hms(2026, 12, 1, 10, 0, 0).unwrap();
    let discovered_at = Utc.with_ymd_and_hms(2026, 12, 1, 12, 30, 0).unwrap();

    sqlx::query(
        "INSERT INTO tracks (spotify_track_id, title, artist, cover_url, metadata_synced_at) \
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(&track_1)
    .bind("First Track")
    .bind("First Artist")
    .bind("https://i.scdn.co/image/first")
    .bind(synced_at)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO tracks (spotify_track_id, title, artist, cover_url, metadata_synced_at, is_available) \
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(&track_2)
    .bind("Second Track")
    .bind("Second Artist")
    .bind("https://i.scdn.co/image/second")
    .bind(synced_at)
    .bind(false)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO calendars (id, share_token, title, timezone, start_date, end_date) \
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(calendar_id)
    .bind(&share_token)
    .bind("December Mix")
    .bind("Europe/Madrid")
    .bind(NaiveDate::from_ymd_opt(2026, 12, 1).unwrap())
    .bind(NaiveDate::from_ymd_opt(2026, 12, 2).unwrap())
    .execute(&pool)
    .await
    .unwrap();

    // Insert Dec 2 before Dec 1 to verify ascending sort by day_date.
    sqlx::query(
        "INSERT INTO calendar_days (calendar_id, day_date, spotify_track_id, discovered_at) \
         VALUES ($1, $2, $3, $4), ($1, $5, $6, $7)",
    )
    .bind(calendar_id)
    .bind(NaiveDate::from_ymd_opt(2026, 12, 2).unwrap())
    .bind(&track_2)
    .bind(Option::<chrono::DateTime<Utc>>::None)
    .bind(NaiveDate::from_ymd_opt(2026, 12, 1).unwrap())
    .bind(&track_1)
    .bind(Some(discovered_at))
    .execute(&pool)
    .await
    .unwrap();

    let loaded = repo
        .find_by_share_link(&ShareLink::parse(&share_token).unwrap())
        .await
        .unwrap()
        .expect("calendar should exist");

    assert_eq!(loaded.id, calendar_id);
    assert_eq!(loaded.share_link.as_str(), share_token);
    assert_eq!(loaded.title.as_str(), "December Mix");
    assert_eq!(loaded.timezone.as_str(), "Europe/Madrid");
    assert_eq!(
        loaded.start_date,
        NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()
    );
    assert_eq!(
        loaded.end_date,
        NaiveDate::from_ymd_opt(2026, 12, 2).unwrap()
    );
    assert_eq!(loaded.days.len(), 2);
    assert_eq!(
        loaded.days[0].date,
        NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()
    );
    assert_eq!(loaded.days[0].discovered_at, Some(discovered_at));
    assert!(loaded.days[0].track.is_available);
    assert_eq!(
        loaded.days[1].date,
        NaiveDate::from_ymd_opt(2026, 12, 2).unwrap()
    );
    assert_eq!(loaded.days[1].discovered_at, None);
    assert!(!loaded.days[1].track.is_available);

    // Verify ON DELETE CASCADE removes calendar_days when parent calendar is deleted.
    sqlx::query("DELETE FROM calendars WHERE id = $1")
        .bind(calendar_id)
        .execute(&pool)
        .await
        .unwrap();

    let remaining_days: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM calendar_days WHERE calendar_id = $1")
            .bind(calendar_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        remaining_days, 0,
        "ON DELETE CASCADE must remove calendar_days"
    );

    sqlx::query("DELETE FROM tracks WHERE spotify_track_id IN ($1, $2)")
        .bind(&track_1)
        .bind(&track_2)
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn postgres_schema_enforces_check_unique_and_foreign_key_constraints() {
    let pool = setup_pool().await;

    // 1. share_token length CHECK (= 22)
    let bad_token = sqlx::query(
        "INSERT INTO calendars (id, share_token, title, timezone, start_date, end_date) \
         VALUES ($1, 'short', 'Valid', 'UTC', '2026-12-01', '2026-12-01')",
    )
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await;
    assert!(
        bad_token.is_err(),
        "share_token != 22 chars must be rejected"
    );

    // 2. title length CHECK (1..=80)
    let empty_title = sqlx::query(
        "INSERT INTO calendars (id, share_token, title, timezone, start_date, end_date) \
         VALUES ($1, $2, '', 'UTC', '2026-12-01', '2026-12-01')",
    )
    .bind(Uuid::new_v4())
    .bind(unique_22_char_id("t0"))
    .execute(&pool)
    .await;
    assert!(empty_title.is_err(), "empty title must be rejected");

    let long_title = "a".repeat(81);
    let too_long_title = sqlx::query(
        "INSERT INTO calendars (id, share_token, title, timezone, start_date, end_date) \
         VALUES ($1, $2, $3, 'UTC', '2026-12-01', '2026-12-01')",
    )
    .bind(Uuid::new_v4())
    .bind(unique_22_char_id("t81"))
    .bind(&long_title)
    .execute(&pool)
    .await;
    assert!(too_long_title.is_err(), "81-char title must be rejected");

    // 3. date span CHECK (end_date >= start_date AND (end_date - start_date) <= 30)
    let reversed_dates = sqlx::query(
        "INSERT INTO calendars (id, share_token, title, timezone, start_date, end_date) \
         VALUES ($1, $2, 'Valid', 'UTC', '2026-12-05', '2026-12-04')",
    )
    .bind(Uuid::new_v4())
    .bind(unique_22_char_id("rev"))
    .execute(&pool)
    .await;
    assert!(
        reversed_dates.is_err(),
        "end_date < start_date must be rejected"
    );

    let span_32_days = sqlx::query(
        "INSERT INTO calendars (id, share_token, title, timezone, start_date, end_date) \
         VALUES ($1, $2, 'Valid', 'UTC', '2026-12-01', '2027-01-01')",
    )
    .bind(Uuid::new_v4())
    .bind(unique_22_char_id("s32"))
    .execute(&pool)
    .await;
    assert!(
        span_32_days.is_err(),
        "32-day span (diff 31) must be rejected"
    );

    // 4. UNIQUE (share_token) and 31-day boundary (diff 30) allowed
    let dup_token = unique_22_char_id("dup");
    let first_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO calendars (id, share_token, title, timezone, start_date, end_date) \
         VALUES ($1, $2, 'Valid 31 days', 'UTC', '2026-12-01', '2026-12-31')",
    )
    .bind(first_id)
    .bind(&dup_token)
    .execute(&pool)
    .await
    .expect("31-day span (diff 30) must succeed");

    let duplicate_insert = sqlx::query(
        "INSERT INTO calendars (id, share_token, title, timezone, start_date, end_date) \
         VALUES ($1, $2, 'Duplicate Token', 'UTC', '2026-12-01', '2026-12-01')",
    )
    .bind(Uuid::new_v4())
    .bind(&dup_token)
    .execute(&pool)
    .await;
    assert!(
        duplicate_insert.is_err(),
        "duplicate share_token must be rejected"
    );

    // 5. Foreign key from calendar_days.spotify_track_id -> tracks(spotify_track_id)
    let missing_track_fk = sqlx::query(
        "INSERT INTO calendar_days (calendar_id, day_date, spotify_track_id) \
         VALUES ($1, '2026-12-01', $2)",
    )
    .bind(first_id)
    .bind(unique_22_char_id("notrk"))
    .execute(&pool)
    .await;
    assert!(
        missing_track_fk.is_err(),
        "unknown spotify_track_id must fail FK check"
    );

    sqlx::query("DELETE FROM calendars WHERE id = $1")
        .bind(first_id)
        .execute(&pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn postgres_discovery_is_idempotent_under_repeated_and_concurrent_mutations() {
    let pool = setup_pool().await;
    let repo: Arc<dyn CalendarRepository> = Arc::new(PostgresCalendarRepository::new(pool.clone()));

    let calendar_id = Uuid::new_v4();
    let share_token = unique_22_char_id("disc");
    let track_1 = unique_22_char_id("dtrk1");
    let track_2 = unique_22_char_id("dtrk2");
    let synced_at = Utc.with_ymd_and_hms(2026, 12, 1, 10, 0, 0).unwrap();
    let day_1 = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
    let day_2 = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();

    sqlx::query(
        "INSERT INTO tracks (spotify_track_id, title, artist, cover_url, metadata_synced_at) \
         VALUES ($1, 'Track One', 'Artist One', 'https://i.scdn.co/image/one', $3), \
                ($2, 'Track Two', 'Artist Two', 'https://i.scdn.co/image/two', $3)",
    )
    .bind(&track_1)
    .bind(&track_2)
    .bind(synced_at)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO calendars (id, share_token, title, timezone, start_date, end_date) \
         VALUES ($1, $2, 'Concurrent Discovery', 'UTC', $3, $4)",
    )
    .bind(calendar_id)
    .bind(&share_token)
    .bind(day_1)
    .bind(day_2)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO calendar_days (calendar_id, day_date, spotify_track_id) \
         VALUES ($1, $2, $3), ($1, $4, $5)",
    )
    .bind(calendar_id)
    .bind(day_1)
    .bind(&track_1)
    .bind(day_2)
    .bind(&track_2)
    .execute(&pool)
    .await
    .unwrap();

    // 1. Repeated mark_day_discovered preserves the original discovered_at timestamp.
    repo.mark_day_discovered(calendar_id, day_1)
        .await
        .expect("first discovery mutation should succeed");

    let share_link = ShareLink::parse(&share_token).unwrap();
    let after_first = repo
        .find_by_share_link(&share_link)
        .await
        .unwrap()
        .expect("calendar should exist");
    let original_timestamp = after_first.days[0]
        .discovered_at
        .expect("day_1 should have discovered_at set");

    repo.mark_day_discovered(calendar_id, day_1)
        .await
        .expect("repeated discovery mutation should succeed idempotently");

    let after_repeat = repo
        .find_by_share_link(&share_link)
        .await
        .unwrap()
        .expect("calendar should exist");
    assert_eq!(
        after_repeat.days[0].discovered_at,
        Some(original_timestamp),
        "repeated discovery must not overwrite original discovered_at"
    );

    // 2. Concurrent simultaneous discoveries on day_2 all succeed cleanly.
    let clock: Arc<dyn Clock> = Arc::new(FixedClock {
        now: Utc.with_ymd_and_hms(2026, 12, 2, 12, 0, 0).unwrap(),
    });
    let use_case = DiscoverCalendarDay::new(Arc::clone(&repo), clock);

    let (r1, r2, r3, r4) = tokio::join!(
        use_case.execute(&share_token, "2026-12-02"),
        use_case.execute(&share_token, "2026-12-02"),
        use_case.execute(&share_token, "2026-12-02"),
        use_case.execute(&share_token, "2026-12-02"),
    );

    let expected_date = day_2;
    for res in [r1, r2, r3, r4] {
        let discovered = res.expect("concurrent discovery must succeed");
        assert_eq!(discovered.date, expected_date);
        assert_eq!(discovered.track.title, "Track Two");
    }

    let after_concurrent = repo
        .find_by_share_link(&share_link)
        .await
        .unwrap()
        .expect("calendar should exist");
    assert!(
        after_concurrent.days[1].discovered_at.is_some(),
        "day_2 must be persistently discovered for subsequent Visitors"
    );

    sqlx::query("DELETE FROM calendars WHERE id = $1")
        .bind(calendar_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM tracks WHERE spotify_track_id IN ($1, $2)")
        .bind(&track_1)
        .bind(&track_2)
        .execute(&pool)
        .await
        .unwrap();
}

struct PostgresRevalidationCatalog {
    responses: Mutex<HashMap<String, Result<Option<CreatorTrack>, SpotifyCatalogError>>>,
    called_ids: Mutex<Vec<String>>,
}

impl PostgresRevalidationCatalog {
    fn new(responses: HashMap<String, Result<Option<CreatorTrack>, SpotifyCatalogError>>) -> Self {
        Self {
            responses: Mutex::new(responses),
            called_ids: Mutex::new(Vec::new()),
        }
    }

    fn called_ids(&self) -> Vec<String> {
        self.called_ids.lock().unwrap().clone()
    }
}

impl SpotifyCatalogPort for PostgresRevalidationCatalog {
    fn search_tracks<'a>(&'a self, _query: &'a str) -> CatalogFuture<'a, Vec<CreatorTrack>> {
        Box::pin(async { Ok(vec![]) })
    }

    fn get_track<'a>(&'a self, id: &'a SpotifyTrackId) -> CatalogFuture<'a, Option<CreatorTrack>> {
        let key = id.as_str().to_string();
        self.called_ids.lock().unwrap().push(key.clone());
        let response = self
            .responses
            .lock()
            .unwrap()
            .get(&key)
            .cloned()
            .unwrap_or(Ok(None));
        Box::pin(async move { response })
    }
}

#[tokio::test]
async fn postgres_shared_tracks_revalidation_updates_200_degrades_404_and_preserves_transient_errors()
 {
    let pool = setup_pool().await;
    let repo: Arc<dyn CalendarRepository> = Arc::new(PostgresCalendarRepository::new(pool.clone()));

    let now = Utc.with_ymd_and_hms(2026, 12, 10, 12, 0, 0).unwrap();
    let discovered_at = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
    let stale_synced_at = now - Duration::hours(25);

    let calendar_a = Uuid::new_v4();
    let calendar_b = Uuid::new_v4();
    let token_a = unique_22_char_id("reva");
    let token_b = unique_22_char_id("revb");

    let track_refresh = unique_22_char_id("r200");
    let track_removed = unique_22_char_id("r404");
    let track_transient = unique_22_char_id("r503");
    let track_undiscovered = unique_22_char_id("rund");

    let day_1 = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
    let day_2 = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
    let day_3 = NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
    let day_4 = NaiveDate::from_ymd_opt(2026, 12, 4).unwrap();

    sqlx::query(
        "INSERT INTO tracks (spotify_track_id, title, artist, cover_url, metadata_synced_at, is_available) \
         VALUES ($1, 'Old Title', 'Old Artist', 'https://i.scdn.co/image/old', $5, FALSE), \
                ($2, 'Keep Cached Title', 'Keep Cached Artist', 'https://i.scdn.co/image/keep', $5, TRUE), \
                ($3, 'Transient Title', 'Transient Artist', 'https://i.scdn.co/image/transient', $5, TRUE), \
                ($4, 'Undiscovered Title', 'Undiscovered Artist', 'https://i.scdn.co/image/undisc', $5, TRUE)",
    )
    .bind(&track_refresh)
    .bind(&track_removed)
    .bind(&track_transient)
    .bind(&track_undiscovered)
    .bind(stale_synced_at)
    .execute(&pool)
    .await
    .unwrap();

    sqlx::query(
        "INSERT INTO calendars (id, share_token, title, timezone, start_date, end_date) \
         VALUES ($1, $2, 'Calendar A', 'UTC', $5, $6), \
                ($3, $4, 'Calendar B', 'UTC', $5, $7)",
    )
    .bind(calendar_a)
    .bind(&token_a)
    .bind(calendar_b)
    .bind(&token_b)
    .bind(day_1)
    .bind(day_4)
    .bind(day_2)
    .execute(&pool)
    .await
    .unwrap();

    // Calendar A has all 4 tracks (3 discovered, 1 undiscovered).
    // Calendar B shares track_refresh and track_removed to prove shared `tracks` table updates propagate.
    sqlx::query(
        "INSERT INTO calendar_days (calendar_id, day_date, spotify_track_id, discovered_at) \
         VALUES ($1, $3, $7, $11), \
                ($1, $4, $8, $11), \
                ($1, $5, $9, $11), \
                ($1, $6, $10, NULL), \
                ($2, $3, $7, $11), \
                ($2, $4, $8, $11)",
    )
    .bind(calendar_a)
    .bind(calendar_b)
    .bind(day_1)
    .bind(day_2)
    .bind(day_3)
    .bind(day_4)
    .bind(&track_refresh)
    .bind(&track_removed)
    .bind(&track_transient)
    .bind(&track_undiscovered)
    .bind(discovered_at)
    .execute(&pool)
    .await
    .unwrap();

    let mut responses = HashMap::new();
    responses.insert(
        track_refresh.clone(),
        Ok(Some(CreatorTrack {
            spotify_track_id: SpotifyTrackId::parse(&track_refresh).unwrap(),
            title: "Refreshed Title".to_string(),
            artist: "Refreshed Artist".to_string(),
            album: "Refreshed Album".to_string(),
            cover_url: "https://i.scdn.co/image/refreshed".to_string(),
        })),
    );
    responses.insert(track_removed.clone(), Ok(None));
    responses.insert(
        track_transient.clone(),
        Err(SpotifyCatalogError::Upstream(
            "Spotify responded with status 503 Service Unavailable".to_string(),
        )),
    );
    let catalog = Arc::new(PostgresRevalidationCatalog::new(responses));
    let clock: Arc<dyn Clock> = Arc::new(FixedClock { now });
    let use_case = GetCalendarByShareLink::new(Arc::clone(&repo), catalog.clone(), clock);

    let _ = use_case
        .execute(&token_a)
        .await
        .expect("calendar A should load immediately");

    // Wait for background task to complete all 3 discovered stale tracks.
    let share_link_b = ShareLink::parse(&token_b).unwrap();
    for _ in 0..100 {
        let loaded_b = repo
            .find_by_share_link(&share_link_b)
            .await
            .unwrap()
            .unwrap();
        if loaded_b.days[0].track.title == "Refreshed Title"
            && !loaded_b.days[1].track.is_available
            && catalog.called_ids().len() == 3
        {
            break;
        }
        tokio::time::sleep(StdDuration::from_millis(15)).await;
    }

    // Wait slightly more to ensure transient error path didn't write anything.
    tokio::time::sleep(StdDuration::from_millis(30)).await;

    let loaded_a = repo
        .find_by_share_link(&ShareLink::parse(&token_a).unwrap())
        .await
        .unwrap()
        .unwrap();
    let loaded_b = repo
        .find_by_share_link(&share_link_b)
        .await
        .unwrap()
        .unwrap();

    // 1. 200 refresh propagated through shared `tracks` table to both calendars.
    for loaded in [&loaded_a, &loaded_b] {
        assert_eq!(loaded.days[0].track.title, "Refreshed Title");
        assert_eq!(loaded.days[0].track.artist, "Refreshed Artist");
        assert_eq!(
            loaded.days[0].track.cover_url,
            "https://i.scdn.co/image/refreshed"
        );
        assert!(loaded.days[0].track.is_available);
        assert_eq!(loaded.days[0].metadata_synced_at, now);

        // 2. 404 degraded is_available = false while preserving cached metadata.
        assert_eq!(loaded.days[1].track.title, "Keep Cached Title");
        assert_eq!(loaded.days[1].track.artist, "Keep Cached Artist");
        assert_eq!(
            loaded.days[1].track.cover_url,
            "https://i.scdn.co/image/keep"
        );
        assert!(!loaded.days[1].track.is_available);
        assert_eq!(loaded.days[1].metadata_synced_at, now);
    }

    // 3. Transient 503 left cached metadata, availability, and stale metadata_synced_at untouched.
    assert_eq!(loaded_a.days[2].track.title, "Transient Title");
    assert_eq!(loaded_a.days[2].track.artist, "Transient Artist");
    assert!(loaded_a.days[2].track.is_available);
    assert_eq!(loaded_a.days[2].metadata_synced_at, stale_synced_at);

    // 4. Undiscovered track was never queried and remains untouched.
    assert_eq!(loaded_a.days[3].metadata_synced_at, stale_synced_at);
    assert!(
        !catalog.called_ids().contains(&track_undiscovered),
        "undiscovered track must never trigger background revalidation"
    );

    sqlx::query("DELETE FROM calendars WHERE id IN ($1, $2)")
        .bind(calendar_a)
        .bind(calendar_b)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM tracks WHERE spotify_track_id IN ($1, $2, $3, $4)")
        .bind(&track_refresh)
        .bind(&track_removed)
        .bind(&track_transient)
        .bind(&track_undiscovered)
        .execute(&pool)
        .await
        .unwrap();
}
