use std::env;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub database_url: String,
    pub bind_addr: String,
    pub static_dir: PathBuf,
    pub creator_secret: String,
    pub cookie_secure: bool,
    pub spotify_client_id: String,
    pub spotify_client_secret: String,
}

impl AppConfig {
    pub fn from_env() -> Result<Self, String> {
        let database_url = env::var("DATABASE_URL")
            .map_err(|_| "DATABASE_URL environment variable is required".to_string())?;
        let bind_addr = env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:3000".to_string());
        let raw_static_dir =
            env::var("STATIC_DIR").unwrap_or_else(|_| "apps/frontend/dist".to_string());
        let static_dir = resolve_static_dir(&raw_static_dir);

        let creator_secret = env::var("CREATOR_SECRET")
            .map_err(|_| "CREATOR_SECRET environment variable is required".to_string())?;
        if creator_secret.trim().is_empty() {
            return Err("CREATOR_SECRET environment variable must not be empty".to_string());
        }

        let cookie_secure = parse_cookie_secure(env::var("COOKIE_SECURE").ok().as_deref())?;

        let spotify_client_id = required_non_empty("SPOTIFY_CLIENT_ID")?;
        let spotify_client_secret = required_non_empty("SPOTIFY_CLIENT_SECRET")?;

        Ok(Self {
            database_url,
            bind_addr,
            static_dir,
            creator_secret,
            cookie_secure,
            spotify_client_id,
            spotify_client_secret,
        })
    }
}

fn required_non_empty(name: &str) -> Result<String, String> {
    let value = env::var(name).map_err(|_| format!("{name} environment variable is required"))?;
    if value.trim().is_empty() {
        return Err(format!("{name} environment variable must not be empty"));
    }
    Ok(value)
}

pub fn parse_cookie_secure(raw: Option<&str>) -> Result<bool, String> {
    match raw.map(str::trim) {
        None | Some("") => Ok(false),
        Some(value) if value.eq_ignore_ascii_case("true") || value == "1" => Ok(true),
        Some(value) if value.eq_ignore_ascii_case("false") || value == "0" => Ok(false),
        Some(other) => Err(format!(
            "COOKIE_SECURE must be a boolean ('true' or 'false'), got '{other}'"
        )),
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

#[cfg(test)]
mod tests {
    use super::parse_cookie_secure;

    #[test]
    fn parse_cookie_secure_handles_defaults_booleans_and_errors() {
        assert_eq!(parse_cookie_secure(None), Ok(false));
        assert_eq!(parse_cookie_secure(Some("")), Ok(false));
        assert_eq!(parse_cookie_secure(Some("false")), Ok(false));
        assert_eq!(parse_cookie_secure(Some("0")), Ok(false));
        assert_eq!(parse_cookie_secure(Some("true")), Ok(true));
        assert_eq!(parse_cookie_secure(Some("TRUE")), Ok(true));
        assert_eq!(parse_cookie_secure(Some("1")), Ok(true));
        assert!(parse_cookie_secure(Some("yes")).is_err());
    }
}
