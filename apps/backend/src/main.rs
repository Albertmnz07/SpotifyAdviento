use std::net::SocketAddr;
use std::sync::Arc;

use sqlx::postgres::PgPoolOptions;
use tracing_subscriber::EnvFilter;

use spotify_adviento::application::calendar::{CalendarRepository, ShareLinkGenerator};
use spotify_adviento::application::clock::Clock;
use spotify_adviento::application::creator_tracks::TrackCache;
use spotify_adviento::application::health::CheckHealth;
use spotify_adviento::infrastructure::clock::SystemClock;
use spotify_adviento::infrastructure::config::AppConfig;
use spotify_adviento::infrastructure::http::auth::CreatorAuthConfig;
use spotify_adviento::infrastructure::http::creator_tracks::CreatorTrackServices;
use spotify_adviento::infrastructure::http::{CalendarServices, build_router};
use spotify_adviento::infrastructure::postgres::{
    PostgresCalendarRepository, PostgresHealthCheck, run_migrations,
};
use spotify_adviento::infrastructure::share_link::CsprngShareLinkGenerator;
use spotify_adviento::infrastructure::spotify::{SpotifyCredentials, SpotifyWebApiCatalog};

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
    let pool = PgPoolOptions::new().connect(&config.database_url).await?;
    run_migrations(&pool).await?;

    let health_port = Arc::new(PostgresHealthCheck::new(pool.clone()));
    let check_health = Arc::new(CheckHealth::new(health_port));

    let auth_config = CreatorAuthConfig::new(config.creator_secret.clone(), config.cookie_secure);
    let calendar_repo: Arc<dyn CalendarRepository> =
        Arc::new(PostgresCalendarRepository::new(pool));
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let catalog = SpotifyWebApiCatalog::new(SpotifyCredentials {
        client_id: config.spotify_client_id.clone(),
        client_secret: config.spotify_client_secret.clone(),
    })
    .into_port();
    let track_cache = Arc::new(TrackCache::default());
    let share_link_generator: Arc<dyn ShareLinkGenerator> = Arc::new(CsprngShareLinkGenerator);

    let calendars = CalendarServices::new(
        calendar_repo,
        clock,
        Arc::clone(&catalog),
        Arc::clone(&track_cache),
        share_link_generator,
    );

    let app = build_router(
        check_health,
        calendars,
        config.static_dir.clone(),
        auth_config,
        CreatorTrackServices::with_cache(catalog, track_cache),
    );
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
