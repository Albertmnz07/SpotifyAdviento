use std::future::Future;
use std::pin::Pin;

use sqlx::PgPool;

use crate::application::health::{HealthCheckError, HealthCheckPort};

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
