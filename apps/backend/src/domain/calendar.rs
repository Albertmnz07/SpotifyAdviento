use std::collections::HashSet;

use chrono::{DateTime, Duration, NaiveDate, Utc};
use chrono_tz::Tz;
use uuid::Uuid;

pub const DEFAULT_CALENDAR_TITLE: &str = "Spotify Advent";
pub const DEFAULT_CALENDAR_TIMEZONE: &str = "Europe/Madrid";
pub const MAX_CALENDAR_TITLE_CHARS: usize = 80;
pub const MAX_CALENDAR_DAYS: usize = 31;
pub const SHARE_LINK_LENGTH: usize = 22;
pub const SPOTIFY_TRACK_ID_LENGTH: usize = 22;
pub const TRACK_METADATA_TTL_SECS: i64 = 24 * 60 * 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DomainError {
    InvalidShareLink,
    InvalidSpotifyTrackId,
    InvalidTitle,
    InvalidTimezone,
    InvalidDate,
    InvalidDateRange,
    InvalidCalendarDays,
}

pub fn parse_calendar_date(raw: &str) -> Result<NaiveDate, DomainError> {
    let bytes = raw.as_bytes();
    if bytes.len() != 10
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !bytes
            .iter()
            .enumerate()
            .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
    {
        return Err(DomainError::InvalidDate);
    }

    NaiveDate::parse_from_str(raw, "%Y-%m-%d").map_err(|_| DomainError::InvalidDate)
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ShareLink(String);

impl ShareLink {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        if raw.len() == SHARE_LINK_LENGTH
            && raw
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            Ok(Self(raw.to_string()))
        } else {
            Err(DomainError::InvalidShareLink)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpotifyTrackId(String);

impl SpotifyTrackId {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        if raw.len() == SPOTIFY_TRACK_ID_LENGTH && raw.bytes().all(|b| b.is_ascii_alphanumeric()) {
            Ok(Self(raw.to_string()))
        } else {
            Err(DomainError::InvalidSpotifyTrackId)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn spotify_uri(&self) -> String {
        format!("spotify:track:{}", self.0)
    }

    pub fn spotify_url(&self) -> String {
        format!("https://open.spotify.com/track/{}", self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarTitle(String);

impl CalendarTitle {
    pub fn parse_or_default(raw: Option<&str>) -> Result<Self, DomainError> {
        let trimmed = raw.map(str::trim).unwrap_or("");
        if trimmed.is_empty() {
            return Ok(Self(DEFAULT_CALENDAR_TITLE.to_string()));
        }
        if trimmed.chars().count() > MAX_CALENDAR_TITLE_CHARS {
            return Err(DomainError::InvalidTitle);
        }
        Ok(Self(trimmed.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalendarTimezone(Tz);

impl CalendarTimezone {
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        raw.parse::<Tz>()
            .map(Self)
            .map_err(|_| DomainError::InvalidTimezone)
    }

    pub fn parse_or_default(raw: Option<&str>) -> Result<Self, DomainError> {
        match raw {
            None => Self::parse(DEFAULT_CALENDAR_TIMEZONE),
            Some(value) => Self::parse(value),
        }
    }

    pub fn as_str(&self) -> &'static str {
        self.0.name()
    }

    pub fn current_date(&self, now_utc: DateTime<Utc>) -> NaiveDate {
        now_utc.with_timezone(&self.0).date_naive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalendarDateRange {
    pub start_date: NaiveDate,
    pub end_date: NaiveDate,
}

impl CalendarDateRange {
    pub fn new(start_date: NaiveDate, end_date: NaiveDate) -> Result<Self, DomainError> {
        let span = (end_date - start_date).num_days();
        if span < 0 || span >= MAX_CALENDAR_DAYS as i64 {
            return Err(DomainError::InvalidDateRange);
        }
        Ok(Self {
            start_date,
            end_date,
        })
    }

    pub fn day_count(&self) -> usize {
        ((self.end_date - self.start_date).num_days() + 1) as usize
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarDayAssignment {
    pub date: NaiveDate,
    pub spotify_track_id: SpotifyTrackId,
}

pub fn validate_day_assignments(
    range: CalendarDateRange,
    mut assignments: Vec<CalendarDayAssignment>,
) -> Result<Vec<CalendarDayAssignment>, DomainError> {
    if assignments.len() != range.day_count() {
        return Err(DomainError::InvalidCalendarDays);
    }

    assignments.sort_by_key(|item| item.date);

    for (offset, item) in assignments.iter().enumerate() {
        let expected = range
            .start_date
            .checked_add_days(chrono::Days::new(offset as u64))
            .ok_or(DomainError::InvalidDateRange)?;
        if item.date != expected {
            return Err(DomainError::InvalidCalendarDays);
        }
    }

    Ok(assignments)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub spotify_track_id: SpotifyTrackId,
    pub title: String,
    pub artist: String,
    pub cover_url: String,
    pub is_available: bool,
}

impl Track {
    pub fn spotify_uri(&self) -> String {
        self.spotify_track_id.spotify_uri()
    }

    pub fn spotify_url(&self) -> String {
        self.spotify_track_id.spotify_url()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredCalendarDay {
    pub date: NaiveDate,
    pub track: Track,
    pub discovered_at: Option<DateTime<Utc>>,
    pub metadata_synced_at: DateTime<Utc>,
}

impl StoredCalendarDay {
    pub fn to_visitor_view(&self, current_date: NaiveDate) -> CalendarDayView {
        if self.discovered_at.is_some() {
            CalendarDayView::Discovered {
                date: self.date,
                track: self.track.clone(),
            }
        } else if self.date <= current_date {
            CalendarDayView::Available { date: self.date }
        } else {
            CalendarDayView::Locked { date: self.date }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredCalendar {
    pub id: Uuid,
    pub share_link: ShareLink,
    pub title: CalendarTitle,
    pub timezone: CalendarTimezone,
    pub start_date: NaiveDate,
    pub end_date: NaiveDate,
    pub days: Vec<StoredCalendarDay>,
}

impl StoredCalendar {
    pub fn to_visitor_view(&self, now_utc: DateTime<Utc>) -> CalendarView {
        let current_date = self.timezone.current_date(now_utc);
        let mut sorted_days = self.days.clone();
        sorted_days.sort_by_key(|day| day.date);

        let days = sorted_days
            .iter()
            .map(|day| day.to_visitor_view(current_date))
            .collect();

        CalendarView {
            title: self.title.as_str().to_string(),
            timezone: self.timezone.as_str().to_string(),
            start_date: self.start_date,
            end_date: self.end_date,
            current_date,
            days,
        }
    }

    pub fn discover_day(
        &self,
        date: NaiveDate,
        now_utc: DateTime<Utc>,
    ) -> Result<DayDiscoveryOutcome, DayDiscoveryError> {
        if date < self.start_date || date > self.end_date {
            return Err(DayDiscoveryError::NotFound);
        }

        let Some(day) = self.days.iter().find(|d| d.date == date) else {
            return Err(DayDiscoveryError::NotFound);
        };

        let current_date = self.timezone.current_date(now_utc);
        if day.discovered_at.is_none() && day.date > current_date {
            return Err(DayDiscoveryError::Locked);
        }

        Ok(DayDiscoveryOutcome {
            day: DiscoveredCalendarDay {
                date: day.date,
                track: day.track.clone(),
            },
            newly_discovered: day.discovered_at.is_none(),
        })
    }

    pub fn stale_discovered_track_ids(&self, now_utc: DateTime<Utc>) -> Vec<SpotifyTrackId> {
        let ttl = Duration::seconds(TRACK_METADATA_TTL_SECS);
        let mut seen = HashSet::new();
        let mut stale = Vec::new();
        for day in &self.days {
            if day.discovered_at.is_some()
                && now_utc.signed_duration_since(day.metadata_synced_at) > ttl
                && seen.insert(day.track.spotify_track_id.clone())
            {
                stale.push(day.track.spotify_track_id.clone());
            }
        }
        stale
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DayDiscoveryError {
    NotFound,
    Locked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayDiscoveryOutcome {
    pub day: DiscoveredCalendarDay,
    pub newly_discovered: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredCalendarDay {
    pub date: NaiveDate,
    pub track: Track,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalendarDayView {
    Locked { date: NaiveDate },
    Available { date: NaiveDate },
    Discovered { date: NaiveDate, track: Track },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarView {
    pub title: String,
    pub timezone: String,
    pub start_date: NaiveDate,
    pub end_date: NaiveDate,
    pub current_date: NaiveDate,
    pub days: Vec<CalendarDayView>,
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, TimeZone};

    use super::*;

    fn track(id: &str) -> Track {
        Track {
            spotify_track_id: SpotifyTrackId::parse(id).unwrap(),
            title: format!("Title {id}"),
            artist: "Artist".to_string(),
            cover_url: format!("https://i.scdn.co/image/{id}"),
            is_available: true,
        }
    }

    #[test]
    fn stale_discovered_track_ids_selects_only_discovered_tracks_strictly_older_than_24h_deduplicated()
     {
        let now = Utc.with_ymd_and_hms(2026, 12, 10, 12, 0, 0).unwrap();
        let discovered_at = Utc.with_ymd_and_hms(2026, 12, 5, 10, 0, 0).unwrap();

        let stale_id = "4cOdK2wGLETKBW3PvgPWqT";
        let exact_24h_id = "7qiZfU4dY1lWllzX7mPBI3";
        let fresh_id = "3n3Ppam7vgaVa1iaRUc9Lp";
        let stale_available_id = "1111111111111111111111";
        let stale_locked_id = "2222222222222222222222";

        let calendar = StoredCalendar {
            id: Uuid::new_v4(),
            share_link: ShareLink::parse("AbCdEfGhIjKlMnOpQrStUv").unwrap(),
            title: CalendarTitle::parse_or_default(Some("Test")).unwrap(),
            timezone: CalendarTimezone::parse("UTC").unwrap(),
            start_date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
            end_date: NaiveDate::from_ymd_opt(2026, 12, 12).unwrap(),
            days: vec![
                // Discovered + 24h + 1s old -> stale
                StoredCalendarDay {
                    date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
                    track: track(stale_id),
                    discovered_at: Some(discovered_at),
                    metadata_synced_at: now - Duration::hours(24) - Duration::seconds(1),
                },
                // Duplicate stale discovered track -> should be deduplicated
                StoredCalendarDay {
                    date: NaiveDate::from_ymd_opt(2026, 12, 2).unwrap(),
                    track: track(stale_id),
                    discovered_at: Some(discovered_at),
                    metadata_synced_at: now - Duration::hours(48),
                },
                // Discovered + exact 24h -> NOT stale (strict > 24h)
                StoredCalendarDay {
                    date: NaiveDate::from_ymd_opt(2026, 12, 3).unwrap(),
                    track: track(exact_24h_id),
                    discovered_at: Some(discovered_at),
                    metadata_synced_at: now - Duration::hours(24),
                },
                // Discovered + 23h -> fresh
                StoredCalendarDay {
                    date: NaiveDate::from_ymd_opt(2026, 12, 4).unwrap(),
                    track: track(fresh_id),
                    discovered_at: Some(discovered_at),
                    metadata_synced_at: now - Duration::hours(23),
                },
                // Available (not discovered) + 48h -> must NOT trigger refresh
                StoredCalendarDay {
                    date: NaiveDate::from_ymd_opt(2026, 12, 10).unwrap(),
                    track: track(stale_available_id),
                    discovered_at: None,
                    metadata_synced_at: now - Duration::hours(48),
                },
                // Locked (future) + 48h -> must NOT trigger refresh
                StoredCalendarDay {
                    date: NaiveDate::from_ymd_opt(2026, 12, 12).unwrap(),
                    track: track(stale_locked_id),
                    discovered_at: None,
                    metadata_synced_at: now - Duration::hours(48),
                },
            ],
        };

        let stale = calendar.stale_discovered_track_ids(now);
        assert_eq!(stale, vec![SpotifyTrackId::parse(stale_id).unwrap()]);
    }
}
