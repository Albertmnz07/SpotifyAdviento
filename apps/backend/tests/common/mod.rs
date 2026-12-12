use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;

use chrono::{DateTime, Utc};

use spotify_adviento::application::calendar::{CalendarRepository, CalendarRepositoryError};
use spotify_adviento::application::clock::Clock;
use spotify_adviento::domain::calendar::{ShareLink, StoredCalendar};

pub struct FixedClock {
    pub now: DateTime<Utc>,
}

impl Clock for FixedClock {
    fn now_utc(&self) -> DateTime<Utc> {
        self.now
    }
}

pub struct InMemoryCalendarRepository {
    calendars: HashMap<String, StoredCalendar>,
}

impl InMemoryCalendarRepository {
    #[allow(dead_code)]
    pub fn empty() -> Self {
        Self {
            calendars: HashMap::new(),
        }
    }

    pub fn with_calendars(items: Vec<StoredCalendar>) -> Self {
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
