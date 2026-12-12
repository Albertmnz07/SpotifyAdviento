use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;

use chrono::{DateTime, NaiveDate, Utc};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::application::calendar::{
    CalendarRepository, CalendarRepositoryError, TrackMetadataUpdate,
};
use crate::application::health::{HealthCheckError, HealthCheckPort};
use crate::domain::calendar::{
    CalendarTimezone, CalendarTitle, ShareLink, SpotifyTrackId, StoredCalendar, StoredCalendarDay,
    Track,
};

pub async fn run_migrations(pool: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    sqlx::migrate!("./migrations").run(pool).await
}

#[derive(Clone)]
pub struct PostgresHealthCheck {
    pool: PgPool,
}

impl PostgresHealthCheck {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

impl HealthCheckPort for PostgresHealthCheck {
    fn check_database(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<(), HealthCheckError>> + Send + '_>> {
        Box::pin(async move {
            sqlx::query("SELECT 1")
                .execute(&self.pool)
                .await
                .map(|_| ())
                .map_err(|err| HealthCheckError::Unavailable(err.to_string()))
        })
    }
}

#[derive(Clone)]
pub struct PostgresCalendarRepository {
    pool: PgPool,
}

impl PostgresCalendarRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(Debug, FromRow)]
struct CalendarRow {
    id: Uuid,
    share_token: String,
    title: String,
    timezone: String,
    start_date: NaiveDate,
    end_date: NaiveDate,
}

#[derive(Debug, FromRow)]
struct CalendarDayTrackRow {
    day_date: NaiveDate,
    discovered_at: Option<DateTime<Utc>>,
    spotify_track_id: String,
    title: String,
    artist: String,
    cover_url: String,
    metadata_synced_at: DateTime<Utc>,
    is_available: bool,
}

impl CalendarRepository for PostgresCalendarRepository {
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
        let token = share_link.as_str().to_string();
        Box::pin(async move {
            let calendar_row = sqlx::query_as::<_, CalendarRow>(
                "SELECT id, share_token, title, timezone, start_date, end_date \
                 FROM calendars \
                 WHERE share_token = $1",
            )
            .bind(&token)
            .fetch_optional(&self.pool)
            .await
            .map_err(|err| CalendarRepositoryError::Storage(err.to_string()))?;

            let Some(calendar_row) = calendar_row else {
                return Ok(None);
            };

            let day_rows = sqlx::query_as::<_, CalendarDayTrackRow>(
                "SELECT cd.day_date, cd.discovered_at, t.spotify_track_id, t.title, t.artist, \
                        t.cover_url, t.metadata_synced_at, t.is_available \
                 FROM calendar_days cd \
                 INNER JOIN tracks t ON t.spotify_track_id = cd.spotify_track_id \
                 WHERE cd.calendar_id = $1 \
                 ORDER BY cd.day_date ASC",
            )
            .bind(calendar_row.id)
            .fetch_all(&self.pool)
            .await
            .map_err(|err| CalendarRepositoryError::Storage(err.to_string()))?;

            let share_link = ShareLink::parse(&calendar_row.share_token).map_err(|_| {
                CalendarRepositoryError::Storage("corrupt share_token in database".to_string())
            })?;
            let title =
                CalendarTitle::parse_or_default(Some(&calendar_row.title)).map_err(|_| {
                    CalendarRepositoryError::Storage("corrupt title in database".to_string())
                })?;
            let timezone = CalendarTimezone::parse(&calendar_row.timezone).map_err(|_| {
                CalendarRepositoryError::Storage("corrupt timezone in database".to_string())
            })?;

            let mut days = Vec::with_capacity(day_rows.len());
            for row in day_rows {
                let spotify_track_id =
                    SpotifyTrackId::parse(&row.spotify_track_id).map_err(|_| {
                        CalendarRepositoryError::Storage(
                            "corrupt spotify_track_id in database".to_string(),
                        )
                    })?;
                days.push(StoredCalendarDay {
                    date: row.day_date,
                    discovered_at: row.discovered_at,
                    metadata_synced_at: row.metadata_synced_at,
                    track: Track {
                        spotify_track_id,
                        title: row.title,
                        artist: row.artist,
                        cover_url: row.cover_url,
                        is_available: row.is_available,
                    },
                });
            }

            Ok(Some(StoredCalendar {
                id: calendar_row.id,
                share_link,
                title,
                timezone,
                start_date: calendar_row.start_date,
                end_date: calendar_row.end_date,
                days,
            }))
        })
    }

    fn mark_day_discovered(
        &self,
        calendar_id: Uuid,
        date: NaiveDate,
    ) -> Pin<Box<dyn Future<Output = Result<(), CalendarRepositoryError>> + Send + '_>> {
        Box::pin(async move {
            sqlx::query(
                "UPDATE calendar_days \
                 SET discovered_at = now() \
                 WHERE calendar_id = $1 AND day_date = $2 AND discovered_at IS NULL",
            )
            .bind(calendar_id)
            .bind(date)
            .execute(&self.pool)
            .await
            .map(|_| ())
            .map_err(|err| CalendarRepositoryError::Storage(err.to_string()))
        })
    }

    fn save_calendar<'a>(
        &'a self,
        calendar: &'a StoredCalendar,
        metadata_synced_at: DateTime<Utc>,
    ) -> Pin<Box<dyn Future<Output = Result<(), CalendarRepositoryError>> + Send + 'a>> {
        Box::pin(async move {
            let mut tx = self
                .pool
                .begin()
                .await
                .map_err(|err| CalendarRepositoryError::Storage(err.to_string()))?;

            let mut seen_tracks = HashSet::new();
            for day in &calendar.days {
                let track_id = day.track.spotify_track_id.as_str();
                if !seen_tracks.insert(track_id) {
                    continue;
                }
                sqlx::query(
                    "INSERT INTO tracks (spotify_track_id, title, artist, cover_url, metadata_synced_at, is_available) \
                     VALUES ($1, $2, $3, $4, $5, TRUE) \
                     ON CONFLICT (spotify_track_id) DO UPDATE SET \
                         title = EXCLUDED.title, \
                         artist = EXCLUDED.artist, \
                         cover_url = EXCLUDED.cover_url, \
                         metadata_synced_at = EXCLUDED.metadata_synced_at, \
                         is_available = TRUE",
                )
                .bind(track_id)
                .bind(&day.track.title)
                .bind(&day.track.artist)
                .bind(&day.track.cover_url)
                .bind(metadata_synced_at)
                .execute(&mut *tx)
                .await
                .map_err(|err| CalendarRepositoryError::Storage(err.to_string()))?;
            }

            sqlx::query(
                "INSERT INTO calendars (id, share_token, title, timezone, start_date, end_date) \
                 VALUES ($1, $2, $3, $4, $5, $6)",
            )
            .bind(calendar.id)
            .bind(calendar.share_link.as_str())
            .bind(calendar.title.as_str())
            .bind(calendar.timezone.as_str())
            .bind(calendar.start_date)
            .bind(calendar.end_date)
            .execute(&mut *tx)
            .await
            .map_err(|err| CalendarRepositoryError::Storage(err.to_string()))?;

            for day in &calendar.days {
                sqlx::query(
                    "INSERT INTO calendar_days (calendar_id, day_date, spotify_track_id, discovered_at) \
                     VALUES ($1, $2, $3, NULL)",
                )
                .bind(calendar.id)
                .bind(day.date)
                .bind(day.track.spotify_track_id.as_str())
                .execute(&mut *tx)
                .await
                .map_err(|err| CalendarRepositoryError::Storage(err.to_string()))?;
            }

            tx.commit()
                .await
                .map_err(|err| CalendarRepositoryError::Storage(err.to_string()))?;

            Ok(())
        })
    }

    fn update_track_metadata(
        &self,
        spotify_track_id: &SpotifyTrackId,
        metadata: TrackMetadataUpdate<'_>,
        synced_at: DateTime<Utc>,
    ) -> Pin<Box<dyn Future<Output = Result<(), CalendarRepositoryError>> + Send + '_>> {
        let track_id = spotify_track_id.as_str().to_string();
        let title = metadata.title.to_string();
        let artist = metadata.artist.to_string();
        let cover_url = metadata.cover_url.to_string();
        Box::pin(async move {
            sqlx::query(
                "UPDATE tracks \
                 SET title = $2, artist = $3, cover_url = $4, is_available = TRUE, \
                     metadata_synced_at = $5 \
                 WHERE spotify_track_id = $1",
            )
            .bind(&track_id)
            .bind(&title)
            .bind(&artist)
            .bind(&cover_url)
            .bind(synced_at)
            .execute(&self.pool)
            .await
            .map(|_| ())
            .map_err(|err| CalendarRepositoryError::Storage(err.to_string()))
        })
    }

    fn mark_track_unavailable(
        &self,
        spotify_track_id: &SpotifyTrackId,
        synced_at: DateTime<Utc>,
    ) -> Pin<Box<dyn Future<Output = Result<(), CalendarRepositoryError>> + Send + '_>> {
        let track_id = spotify_track_id.as_str().to_string();
        Box::pin(async move {
            sqlx::query(
                "UPDATE tracks \
                 SET is_available = FALSE, metadata_synced_at = $2 \
                 WHERE spotify_track_id = $1",
            )
            .bind(&track_id)
            .bind(synced_at)
            .execute(&self.pool)
            .await
            .map(|_| ())
            .map_err(|err| CalendarRepositoryError::Storage(err.to_string()))
        })
    }
}
