use std::env;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub database_url: String,
    pub bind_addr: String,
    pub static_dir: PathBuf,
}

impl AppConfig {
    pub fn from_env() -> Result<Self, String> {
        let database_url = env::var("DATABASE_URL")
            .map_err(|_| "DATABASE_URL environment variable is required".to_string())?;
        let bind_addr = env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:3000".to_string());
        let raw_static_dir =
            env::var("STATIC_DIR").unwrap_or_else(|_| "apps/frontend/dist".to_string());
        let static_dir = resolve_static_dir(&raw_static_dir);

        Ok(Self {
            database_url,
            bind_addr,
            static_dir,
        })
    }
}

fn resolve_static_dir(raw: &str) -> PathBuf {
    let direct = PathBuf::from(raw);
    if direct.is_absolute() || direct.exists() {
        return direct;
    }

    let workspace_relative = Path::new("../..").join(raw);
    if workspace_relative.exists() {
        return workspace_relative;
    }

    direct
}
