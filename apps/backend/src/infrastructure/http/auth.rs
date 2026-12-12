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

pub type NowUnixFn = Arc<dyn Fn() -> u64 + Send + Sync>;

#[derive(Clone)]
pub struct CreatorAuthConfig {
    pub creator_secret: String,
    pub cookie_secure: bool,
    pub session_ttl: Duration,
    pub max_failed_attempts: usize,
    pub rate_limit_window: Duration,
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
            now_unix: Arc::new(system_now_unix),
        }
    }

    pub fn with_now_unix(mut self, now_unix: NowUnixFn) -> Self {
        self.now_unix = now_unix;
        self
    }
}

fn system_now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub struct CreatorAuth {
    config: CreatorAuthConfig,
    failed_attempts: Mutex<HashMap<String, Vec<u64>>>,
}

impl CreatorAuth {
    pub fn new(config: CreatorAuthConfig) -> Self {
        Self {
            config,
            failed_attempts: Mutex::new(HashMap::new()),
        }
    }

    pub fn check_rate_limit(&self, client_key: &str) -> Option<u64> {
        let now = (self.config.now_unix)();
        let window_secs = self.config.rate_limit_window.as_secs();
        let cutoff = now.saturating_sub(window_secs);

        let mut map = self
            .failed_attempts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let attempts = map.get_mut(client_key)?;
        attempts.retain(|&ts| ts > cutoff);

        if attempts.len() >= self.config.max_failed_attempts {
            let oldest = attempts.first().copied().unwrap_or(now);
            let retry_after = oldest
                .saturating_add(window_secs)
                .saturating_sub(now)
                .max(1);
            Some(retry_after)
        } else {
            if attempts.is_empty() {
                map.remove(client_key);
            }
            None
        }
    }

    pub fn record_failed_attempt(&self, client_key: &str) {
        let now = (self.config.now_unix)();
        let window_secs = self.config.rate_limit_window.as_secs();
        let cutoff = now.saturating_sub(window_secs);

        let mut map = self
            .failed_attempts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let attempts = map.entry(client_key.to_string()).or_default();
        attempts.retain(|&ts| ts > cutoff);
        attempts.push(now);
    }

    pub fn clear_failed_attempts(&self, client_key: &str) {
        let mut map = self
            .failed_attempts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        map.remove(client_key);
    }

    pub fn is_authenticated(&self, headers: &HeaderMap) -> bool {
        let Some(token) = extract_cookie(headers, CREATOR_SESSION_COOKIE_NAME) else {
            return false;
        };
        self.verify_session_token(token)
    }

    pub fn verify_secret(&self, candidate: &str) -> bool {
        let expected_digest = Sha256::digest(self.config.creator_secret.as_bytes());
        let candidate_digest = Sha256::digest(candidate.as_bytes());
        bool::from(expected_digest.ct_eq(&candidate_digest))
    }

    pub fn issue_session_cookie(&self) -> Result<HeaderValue, String> {
        let now = (self.config.now_unix)();
        let exp = now.saturating_add(self.config.session_ttl.as_secs());
        let mut mac = HmacSha256::new_from_slice(self.config.creator_secret.as_bytes())
            .map_err(|err| format!("failed to initialize HMAC: {err}"))?;
        mac.update(format!("v1:{exp}").as_bytes());
        let sig_b64 = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
        let token = format!("{exp}.{sig_b64}");

        let max_age = self.config.session_ttl.as_secs();
        let secure_attr = if self.config.cookie_secure {
            "; Secure"
        } else {
            ""
        };
        let raw_cookie = format!(
            "{CREATOR_SESSION_COOKIE_NAME}={token}; HttpOnly; SameSite=Lax; Path={CREATOR_SESSION_COOKIE_PATH}; Max-Age={max_age}{secure_attr}"
        );
        HeaderValue::from_str(&raw_cookie)
            .map_err(|err| format!("invalid Set-Cookie header value: {err}"))
    }

    pub fn clear_session_cookie(&self) -> HeaderValue {
        let secure_attr = if self.config.cookie_secure {
            "; Secure"
        } else {
            ""
        };
        let raw_cookie = format!(
            "{CREATOR_SESSION_COOKIE_NAME}=; HttpOnly; SameSite=Lax; Path={CREATOR_SESSION_COOKIE_PATH}; Max-Age=0{secure_attr}"
        );
        HeaderValue::from_str(&raw_cookie).expect("static clear cookie header is always valid")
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

        let Ok(mut mac) = HmacSha256::new_from_slice(self.config.creator_secret.as_bytes()) else {
            return false;
        };
        mac.update(format!("v1:{exp}").as_bytes());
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
    headers: HeaderMap,
    extensions: Extensions,
    payload: Result<Json<CreatorSessionLoginRequestDto>, JsonRejection>,
) -> Response {
    let client_key = extract_client_key(&headers, &extensions);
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

fn extract_client_key(headers: &HeaderMap, extensions: &Extensions) -> String {
    if let Some(forwarded) = headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return forwarded.to_string();
    }

    if let Some(ConnectInfo(addr)) = extensions.get::<ConnectInfo<SocketAddr>>() {
        return addr.ip().to_string();
    }

    "default".to_string()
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
