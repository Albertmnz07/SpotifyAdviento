use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::application::clock::Clock;
use crate::domain::calendar::{CalendarView, ShareLink, StoredCalendar};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalendarRepositoryError {
    Storage(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GetCalendarError {
    NotFound,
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
