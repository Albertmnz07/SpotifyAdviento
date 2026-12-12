use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use chrono::NaiveDate;
use uuid::Uuid;

use crate::application::clock::Clock;
use crate::domain::calendar::{
    CalendarView, DayDiscoveryError, DiscoveredCalendarDay, ShareLink, StoredCalendar,
    parse_calendar_date,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalendarRepositoryError {
    Storage(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GetCalendarError {
    NotFound,
    Repository(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoverCalendarDayError {
    InvalidDate,
    NotFound,
    Locked,
    Repository(String),
}

pub trait CalendarRepository: Send + Sync {
    fn find_by_share_link(
        &self,
        share_link: &ShareLink,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<Option<StoredCalendar>, CalendarRepositoryError>>
                + Send
                + '_,
        >,
    >;

    fn mark_day_discovered(
        &self,
        calendar_id: Uuid,
        date: NaiveDate,
    ) -> Pin<Box<dyn Future<Output = Result<(), CalendarRepositoryError>> + Send + '_>>;
}

#[derive(Clone)]
pub struct GetCalendarByShareLink {
    repository: Arc<dyn CalendarRepository>,
    clock: Arc<dyn Clock>,
}

impl GetCalendarByShareLink {
    pub fn new(repository: Arc<dyn CalendarRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { repository, clock }
    }

    pub async fn execute(&self, raw_share_link: &str) -> Result<CalendarView, GetCalendarError> {
        let Ok(share_link) = ShareLink::parse(raw_share_link) else {
            return Err(GetCalendarError::NotFound);
        };

        let calendar = self
            .repository
            .find_by_share_link(&share_link)
            .await
            .map_err(|CalendarRepositoryError::Storage(msg)| GetCalendarError::Repository(msg))?;

        let Some(calendar) = calendar else {
            return Err(GetCalendarError::NotFound);
        };

        Ok(calendar.to_visitor_view(self.clock.now_utc()))
    }
}

#[derive(Clone)]
pub struct DiscoverCalendarDay {
    repository: Arc<dyn CalendarRepository>,
    clock: Arc<dyn Clock>,
}

impl DiscoverCalendarDay {
    pub fn new(repository: Arc<dyn CalendarRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { repository, clock }
    }

    pub async fn execute(
        &self,
        raw_share_link: &str,
        raw_date: &str,
    ) -> Result<DiscoveredCalendarDay, DiscoverCalendarDayError> {
        let Ok(date) = parse_calendar_date(raw_date) else {
            return Err(DiscoverCalendarDayError::InvalidDate);
        };

        let Ok(share_link) = ShareLink::parse(raw_share_link) else {
            return Err(DiscoverCalendarDayError::NotFound);
        };

        let calendar = self
            .repository
            .find_by_share_link(&share_link)
            .await
            .map_err(|CalendarRepositoryError::Storage(msg)| {
                DiscoverCalendarDayError::Repository(msg)
            })?;

        let Some(calendar) = calendar else {
            return Err(DiscoverCalendarDayError::NotFound);
        };

        let outcome =
            calendar
                .discover_day(date, self.clock.now_utc())
                .map_err(|err| match err {
                    DayDiscoveryError::NotFound => DiscoverCalendarDayError::NotFound,
                    DayDiscoveryError::Locked => DiscoverCalendarDayError::Locked,
                })?;

        if outcome.newly_discovered {
            self.repository
                .mark_day_discovered(calendar.id, date)
                .await
                .map_err(|CalendarRepositoryError::Storage(msg)| {
                    DiscoverCalendarDayError::Repository(msg)
                })?;
        }

        Ok(outcome.day)
    }
}
