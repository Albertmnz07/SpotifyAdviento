use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use uuid::Uuid;

pub const DEFAULT_CALENDAR_TITLE: &str = "Spotify Advent";
pub const MAX_CALENDAR_TITLE_CHARS: usize = 80;
pub const SHARE_LINK_LENGTH: usize = 22;
pub const SPOTIFY_TRACK_ID_LENGTH: usize = 22;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DomainError {
    InvalidShareLink,
    InvalidSpotifyTrackId,
    InvalidTitle,
    InvalidTimezone,
    InvalidDate,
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

    pub fn as_str(&self) -> &'static str {
        self.0.name()
    }

    pub fn current_date(&self, now_utc: DateTime<Utc>) -> NaiveDate {
        now_utc.with_timezone(&self.0).date_naive()
    }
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
