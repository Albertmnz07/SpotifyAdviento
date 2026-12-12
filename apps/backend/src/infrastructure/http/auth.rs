use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{Extensions, HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::infrastructure::http::error::ApiErrorResponse;

type HmacSha256 = Hmac<Sha256>;

pub const CREATOR_SESSION_COOKIE_NAME: &str = "creator_session";
pub const CREATOR_SESSION_COOKIE_PATH: &str = "/api/creator";
pub const CREATOR_SESSION_TTL_SECS: u64 = 604_800; // 7 days
pub const DEFAULT_MAX_FAILED_ATTEMPTS: usize = 5;
pub const DEFAULT_RATE_LIMIT_WINDOW_SECS: u64 = 60;
pub const DEFAULT_MAX_TRACKED_CLIENTS: usize = 10_000;

pub type NowUnixFn = Arc<dyn Fn() -> u64 + Send + Sync>;

#[derive(Clone)]
pub struct CreatorAuthConfig {
    pub creator_secret: String,
    pub cookie_secure: bool,
    pub session_ttl: Duration,
    pub max_failed_attempts: usize,
    pub rate_limit_window: Duration,
    pub max_tracked_clients: usize,
    pub now_unix: NowUnixFn,
}

impl CreatorAuthConfig {
    pub fn new(creator_secret: impl Into<String>, cookie_secure: bool) -> Self {
        Self {
            creator_secret: creator_secret.into(),
            cookie_secure,
            session_ttl: Duration::from_secs(CREATOR_SESSION_TTL_SECS),
            max_failed_attempts: DEFAULT_MAX_FAILED_ATTEMPTS,
            rate_limit_window: Duration::from_secs(DEFAULT_RATE_LIMIT_WINDOW_SECS),
            max_tracked_clients: DEFAULT_MAX_TRACKED_CLIENTS,
            now_unix: Arc::new(system_now_unix),
        }
    }

    pub fn with_now_unix(mut self, now_unix: NowUnixFn) -> Self {
        self.now_unix = now_unix;
        self
    }

    pub fn with_max_tracked_clients(mut self, max_tracked_clients: usize) -> Self {
        self.max_tracked_clients = max_tracked_clients;
        self
    }
}

fn system_now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub struct LoginRateLimiter {
    max_failed_attempts: usize,
    window: Duration,
    max_entries: usize,
    now_unix: NowUnixFn,
    failed_attempts: Mutex<HashMap<String, Vec<u64>>>,
}

impl LoginRateLimiter {
    pub fn new(
        max_failed_attempts: usize,
        window: Duration,
        max_entries: usize,
        now_unix: NowUnixFn,
    ) -> Self {
        Self {
            max_failed_attempts,
            window,
            max_entries,
            now_unix,
            failed_attempts: Mutex::new(HashMap::new()),
        }
    }

    pub fn check(&self, client_key: &str) -> Option<u64> {
        let now = (self.now_unix)();
        let window_secs = self.window.as_secs();
        let cutoff = now.saturating_sub(window_secs);

        let mut map = self.lock_map();
        Self::prune_expired(&mut map, cutoff);

        let attempts = map.get(client_key)?;
        if attempts.len() >= self.max_failed_attempts {
            let oldest = attempts.first().copied().unwrap_or(now);
            let retry_after = oldest
                .saturating_add(window_secs)
                .saturating_sub(now)
                .max(1);
            Some(retry_after)
        } else {
            None
        }
    }

    pub fn record_failure(&self, client_key: &str) {
        if self.max_entries == 0 {
            return;
        }

        let now = (self.now_unix)();
        let cutoff = now.saturating_sub(self.window.as_secs());

        let mut map = self.lock_map();
        Self::prune_expired(&mut map, cutoff);

        if !map.contains_key(client_key)
            && map.len() >= self.max_entries
            && let Some(evict_key) = map
                .iter()
                .min_by_key(|(_, attempts)| attempts.last().copied().unwrap_or(0))
                .map(|(key, _)| key.clone())
        {
            map.remove(&evict_key);
        }

        map.entry(client_key.to_string()).or_default().push(now);
    }

    pub fn clear(&self, client_key: &str) {
        let mut map = self.lock_map();
        map.remove(client_key);
    }

    #[cfg(test)]
    fn tracked_client_count(&self) -> usize {
        self.lock_map().len()
    }

    fn lock_map(&self) -> std::sync::MutexGuard<'_, HashMap<String, Vec<u64>>> {
        self.failed_attempts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn prune_expired(map: &mut HashMap<String, Vec<u64>>, cutoff: u64) {
        map.retain(|_, attempts| {
            attempts.retain(|&ts| ts > cutoff);
            !attempts.is_empty()
        });
    }
}

pub struct CreatorAuth {
    config: CreatorAuthConfig,
    rate_limiter: LoginRateLimiter,
}

impl CreatorAuth {
    pub fn new(config: CreatorAuthConfig) -> Self {
        let rate_limiter = LoginRateLimiter::new(
            config.max_failed_attempts,
            config.rate_limit_window,
            config.max_tracked_clients,
            Arc::clone(&config.now_unix),
        );
        Self {
            config,
            rate_limiter,
        }
    }

    pub fn check_rate_limit(&self, client_key: &str) -> Option<u64> {
        self.rate_limiter.check(client_key)
    }

    pub fn record_failed_attempt(&self, client_key: &str) {
        self.rate_limiter.record_failure(client_key);
    }

    pub fn clear_failed_attempts(&self, client_key: &str) {
        self.rate_limiter.clear(client_key);
    }

    pub fn is_authenticated(&self, headers: &HeaderMap) -> bool {
        let Some(token) = extract_cookie(headers, CREATOR_SESSION_COOKIE_NAME) else {
            return false;
        };
        self.verify_session_token(token)
    }

    /// Stable per-session identifier (the session cookie value) for rate limiting.
    pub fn session_key(&self, headers: &HeaderMap) -> Option<String> {
        extract_cookie(headers, CREATOR_SESSION_COOKIE_NAME).map(str::to_owned)
    }

    pub fn verify_secret(&self, candidate: &str) -> bool {
        let expected_digest = Sha256::digest(self.config.creator_secret.as_bytes());
        let candidate_digest = Sha256::digest(candidate.as_bytes());
        bool::from(expected_digest.ct_eq(&candidate_digest))
    }

    pub fn issue_session_cookie(&self) -> Result<HeaderValue, String> {
        let now = (self.config.now_unix)();
        let max_age = self.config.session_ttl.as_secs();
        let exp = now.saturating_add(max_age);
        let mac = self.init_session_mac(exp)?;
        let sig_b64 = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
        let token = format!("{exp}.{sig_b64}");

        let raw_cookie = self.format_session_cookie(&token, max_age);
        HeaderValue::from_str(&raw_cookie)
            .map_err(|err| format!("invalid Set-Cookie header value: {err}"))
    }

    pub fn clear_session_cookie(&self) -> HeaderValue {
        let raw_cookie = self.format_session_cookie("", 0);
        HeaderValue::from_str(&raw_cookie).expect("static clear cookie header is always valid")
    }

    fn init_session_mac(&self, exp: u64) -> Result<HmacSha256, String> {
        let mut mac = HmacSha256::new_from_slice(self.config.creator_secret.as_bytes())
            .map_err(|err| format!("failed to initialize HMAC: {err}"))?;
        mac.update(format!("v1:{exp}").as_bytes());
        Ok(mac)
    }

    fn format_session_cookie(&self, value: &str, max_age: u64) -> String {
        let secure_attr = if self.config.cookie_secure {
            "; Secure"
        } else {
            ""
        };
        format!(
            "{CREATOR_SESSION_COOKIE_NAME}={value}; HttpOnly; SameSite=Lax; Path={CREATOR_SESSION_COOKIE_PATH}; Max-Age={max_age}{secure_attr}"
        )
    }

    fn verify_session_token(&self, token: &str) -> bool {
        let mut parts = token.split('.');
        let (Some(exp_str), Some(sig_b64), None) = (parts.next(), parts.next(), parts.next())
        else {
            return false;
        };

        let Ok(exp) = exp_str.parse::<u64>() else {
            return false;
        };

        let Ok(sig_bytes) = URL_SAFE_NO_PAD.decode(sig_b64) else {
            return false;
        };

        let Ok(mac) = self.init_session_mac(exp) else {
            return false;
        };
        if mac.verify_slice(&sig_bytes).is_err() {
            return false;
        }

        let now = (self.config.now_unix)();
        now < exp
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatorSessionLoginRequestDto {
    pub secret: String,
}

#[derive(Debug, Serialize)]
pub struct CreatorSessionResponseDto {
    pub authenticated: bool,
}

pub async fn get_creator_session(
    State(auth): State<Arc<CreatorAuth>>,
    headers: HeaderMap,
) -> Response {
    let authenticated = auth.is_authenticated(&headers);
    (
        StatusCode::OK,
        Json(CreatorSessionResponseDto { authenticated }),
    )
        .into_response()
}

pub async fn post_creator_session(
    State(auth): State<Arc<CreatorAuth>>,
    extensions: Extensions,
    payload: Result<Json<CreatorSessionLoginRequestDto>, JsonRejection>,
) -> Response {
    let client_key = extract_client_key(&extensions);
    if let Some(retry_after) = auth.check_rate_limit(&client_key) {
        let mut response =
            ApiErrorResponse::rate_limited("Too many failed login attempts. Try again later.")
                .into_response();
        if let Ok(val) = HeaderValue::from_str(&retry_after.to_string()) {
            response.headers_mut().insert(header::RETRY_AFTER, val);
        }
        return response;
    }

    let Json(body) = match payload {
        Ok(json) => json,
        Err(_) => {
            return ApiErrorResponse::invalid_request(
                "Request body must contain a non-empty secret",
            )
            .into_response();
        }
    };

    if body.secret.is_empty() {
        return ApiErrorResponse::invalid_request("Secret must not be empty").into_response();
    }

    if !auth.verify_secret(&body.secret) {
        auth.record_failed_attempt(&client_key);
        return ApiErrorResponse::unauthorized("Invalid access secret").into_response();
    }

    auth.clear_failed_attempts(&client_key);

    let cookie = match auth.issue_session_cookie() {
        Ok(value) => value,
        Err(err) => {
            tracing::error!(error = %err, "failed to issue creator session cookie");
            return ApiErrorResponse::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                crate::infrastructure::http::error::ApiErrorCode::InternalError,
                "Failed to establish session",
            )
            .into_response();
        }
    };

    let mut response = (
        StatusCode::OK,
        Json(CreatorSessionResponseDto {
            authenticated: true,
        }),
    )
        .into_response();
    response.headers_mut().insert(header::SET_COOKIE, cookie);
    response
}

pub async fn delete_creator_session(State(auth): State<Arc<CreatorAuth>>) -> Response {
    let mut response = StatusCode::NO_CONTENT.into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, auth.clear_session_cookie());
    response
}

pub async fn require_creator_session(
    State(auth): State<Arc<CreatorAuth>>,
    request: Request,
    next: Next,
) -> Response {
    if !auth.is_authenticated(request.headers()) {
        return ApiErrorResponse::unauthorized("Creator authentication required").into_response();
    }
    next.run(request).await
}

fn extract_client_key(extensions: &Extensions) -> String {
    if let Some(ConnectInfo(addr)) = extensions.get::<ConnectInfo<SocketAddr>>() {
        return addr.ip().to_string();
    }

    "unknown".to_string()
}

fn extract_cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    for value in headers.get_all(header::COOKIE) {
        let Ok(raw) = value.to_str() else {
            continue;
        };
        for part in raw.split(';') {
            let trimmed = part.trim();
            if let Some((k, v)) = trimmed.split_once('=')
                && k.trim() == name
            {
                return Some(v.trim());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    #[test]
    fn rate_limiter_prunes_expired_client_buckets_on_check_and_record() {
        let now = Arc::new(AtomicU64::new(1_000));
        let clock = Arc::clone(&now);
        let limiter = LoginRateLimiter::new(
            3,
            Duration::from_secs(60),
            100,
            Arc::new(move || clock.load(Ordering::Relaxed)),
        );

        limiter.record_failure("198.51.100.1");
        limiter.record_failure("198.51.100.2");
        assert_eq!(limiter.tracked_client_count(), 2);

        // Advance past the 60s sliding window
        now.store(1_061, Ordering::Relaxed);
        assert_eq!(limiter.check("198.51.100.3"), None);
        assert_eq!(
            limiter.tracked_client_count(),
            0,
            "expired buckets must be removed on sweep"
        );
    }

    #[test]
    fn rate_limiter_bounds_tracked_clients_by_evicting_oldest_bucket() {
        let now = Arc::new(AtomicU64::new(2_000));
        let clock = Arc::clone(&now);
        let limiter = LoginRateLimiter::new(
            2,
            Duration::from_secs(60),
            2,
            Arc::new(move || clock.load(Ordering::Relaxed)),
        );

        limiter.record_failure("198.51.100.1");
        now.store(2_010, Ordering::Relaxed);
        limiter.record_failure("198.51.100.2");
        assert_eq!(limiter.tracked_client_count(), 2);

        // Recording a 3rd distinct client evicts the oldest bucket (198.51.100.1)
        now.store(2_020, Ordering::Relaxed);
        limiter.record_failure("198.51.100.3");
        assert_eq!(limiter.tracked_client_count(), 2);

        // 198.51.100.2 still has its prior attempt, so 1 more reaches limit (2)
        limiter.record_failure("198.51.100.2");
        assert!(limiter.check("198.51.100.2").is_some());

        // 198.51.100.1 was evicted, so recording 1 failure does not immediately block it
        limiter.record_failure("198.51.100.1");
        assert!(limiter.check("198.51.100.1").is_none());
        assert_eq!(limiter.tracked_client_count(), 2);
    }
}
