use std::net::SocketAddr;
use std::sync::Arc;

use sqlx::postgres::PgPoolOptions;
use tracing_subscriber::EnvFilter;

use spotify_adviento::application::health::CheckHealth;
use spotify_adviento::infrastructure::config::AppConfig;
use spotify_adviento::infrastructure::http::auth::CreatorAuthConfig;
use spotify_adviento::infrastructure::http::build_router;
use spotify_adviento::infrastructure::postgres::PostgresHealthCheck;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    if dotenvy::dotenv().is_err() {
        let _ = dotenvy::from_filename("../../.env");
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let config = AppConfig::from_env()?;
    let pool = PgPoolOptions::new().connect_lazy(&config.database_url)?;

    let health_port = Arc::new(PostgresHealthCheck::new(pool));
    let check_health = Arc::new(CheckHealth::new(health_port));

    let auth_config = CreatorAuthConfig::new(config.creator_secret.clone(), config.cookie_secure);
    let app = build_router(check_health, config.static_dir.clone(), auth_config);
    let listener = tokio::net::TcpListener::bind(&config.bind_addr).await?;

    tracing::info!(
        bind_addr = %config.bind_addr,
        static_dir = %config.static_dir.display(),
        "listening"
    );

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}
