use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::domain::HealthStatus;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HealthCheckError {
    Unavailable(String),
}

pub trait HealthCheckPort: Send + Sync {
    fn check_database(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<(), HealthCheckError>> + Send + '_>>;
}

#[derive(Clone)]
pub struct CheckHealth {
    port: Arc<dyn HealthCheckPort>,
}

impl CheckHealth {
    pub fn new(port: Arc<dyn HealthCheckPort>) -> Self {
        Self { port }
    }

    pub async fn execute(&self) -> Result<HealthStatus, HealthCheckError> {
        self.port.check_database().await?;
        Ok(HealthStatus::Ok)
    }
}
