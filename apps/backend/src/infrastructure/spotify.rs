use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use tokio::sync::Mutex;

use crate::application::creator_tracks::{
    CatalogFuture, CreatorTrack, MAX_SEARCH_RESULTS, SpotifyCatalogError, SpotifyCatalogPort,
};
use crate::domain::calendar::SpotifyTrackId;

pub const SPOTIFY_TOKEN_URL: &str = "https://accounts.spotify.com/api/token";
pub const SPOTIFY_API_BASE_URL: &str = "https://api.spotify.com";
const TOKEN_RENEW_MARGIN: Duration = Duration::from_secs(60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone)]
pub struct SpotifyCredentials {
    pub client_id: String,
    pub client_secret: String,
}

struct CachedToken {
    value: String,
    renew_at: Instant,
}

/// Spotify Web API adapter using the OAuth 2.0 Client Credentials flow.
/// Credentials never leave the server; the bearer token is cached in memory.
pub struct SpotifyWebApiCatalog {
    http: reqwest::Client,
    credentials: SpotifyCredentials,
    token_url: String,
    api_base_url: String,
    token: Mutex<Option<CachedToken>>,
}

impl SpotifyWebApiCatalog {
    pub fn new(credentials: SpotifyCredentials) -> Self {
        Self::with_endpoints(credentials, SPOTIFY_TOKEN_URL, SPOTIFY_API_BASE_URL)
    }

    pub fn with_endpoints(
        credentials: SpotifyCredentials,
        token_url: impl Into<String>,
        api_base_url: impl Into<String>,
    ) -> Self {
        let http = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .expect("failed to build HTTP client");
        Self {
            http,
            credentials,
            token_url: token_url.into(),
            api_base_url: api_base_url.into().trim_end_matches('/').to_string(),
            token: Mutex::new(None),
        }
    }

    pub fn into_port(self) -> Arc<dyn SpotifyCatalogPort> {
        Arc::new(self)
    }

    async fn bearer_token(&self) -> Result<String, SpotifyCatalogError> {
        let mut guard = self.token.lock().await;
        if let Some(cached) = guard.as_ref()
            && Instant::now() < cached.renew_at
        {
            return Ok(cached.value.clone());
        }

        let response = self
            .http
            .post(&self.token_url)
            .basic_auth(
                &self.credentials.client_id,
                Some(&self.credentials.client_secret),
            )
            .form(&[("grant_type", "client_credentials")])
            .send()
            .await
            .map_err(upstream)?;
        let response = check_status(response)?;
        let body: TokenResponse = response.json().await.map_err(upstream)?;

        let lifetime = Duration::from_secs(body.expires_in);
        let renew_at = Instant::now() + lifetime.saturating_sub(TOKEN_RENEW_MARGIN);
        let value = body.access_token;
        *guard = Some(CachedToken {
            value: value.clone(),
            renew_at,
        });
        Ok(value)
    }

    async fn invalidate_token(&self) {
        *self.token.lock().await = None;
    }

    /// GET an API path. A single `401` triggers a token refresh and one retry.
    async fn api_get(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<reqwest::Response, SpotifyCatalogError> {
        let url = format!("{}{}", self.api_base_url, path);
        for attempt in 0..2 {
            let token = self.bearer_token().await?;
            let response = self
                .http
                .get(&url)
                .query(query)
                .bearer_auth(token)
                .send()
                .await
                .map_err(upstream)?;
            if response.status() == reqwest::StatusCode::UNAUTHORIZED && attempt == 0 {
                self.invalidate_token().await;
                continue;
            }
            return Ok(response);
        }
        Err(SpotifyCatalogError::Upstream(
            "Spotify rejected credentials".to_string(),
        ))
    }
}

impl SpotifyCatalogPort for SpotifyWebApiCatalog {
    fn search_tracks<'a>(&'a self, query: &'a str) -> CatalogFuture<'a, Vec<CreatorTrack>> {
        Box::pin(async move {
            let response = self
                .api_get(
                    "/v1/search",
                    &[
                        ("q", query),
                        ("type", "track"),
                        ("limit", &MAX_SEARCH_RESULTS.to_string()),
                    ],
                )
                .await?;
            let response = check_status(response)?;
            let body: SearchBody = response.json().await.map_err(upstream)?;
            Ok(body
                .tracks
                .items
                .into_iter()
                .flatten()
                .filter_map(ApiTrack::into_creator_track)
                .collect())
        })
    }

    fn get_track<'a>(&'a self, id: &'a SpotifyTrackId) -> CatalogFuture<'a, Option<CreatorTrack>> {
        Box::pin(async move {
            let response = self
                .api_get(&format!("/v1/tracks/{}", id.as_str()), &[])
                .await?;
            if matches!(
                response.status(),
                reqwest::StatusCode::NOT_FOUND | reqwest::StatusCode::BAD_REQUEST
            ) {
                return Ok(None);
            }
            let response = check_status(response)?;
            let track: ApiTrack = response.json().await.map_err(upstream)?;
            track
                .into_creator_track()
                .map(Some)
                .ok_or_else(|| SpotifyCatalogError::Upstream("incomplete track metadata".into()))
        })
    }
}

fn upstream(err: reqwest::Error) -> SpotifyCatalogError {
    // Never include the URL/credentials in the message.
    SpotifyCatalogError::Upstream(err.without_url().to_string())
}

fn check_status(response: reqwest::Response) -> Result<reqwest::Response, SpotifyCatalogError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        let retry_after_secs = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok());
        return Err(SpotifyCatalogError::RateLimited { retry_after_secs });
    }
    Err(SpotifyCatalogError::Upstream(format!(
        "Spotify responded with status {status}"
    )))
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: u64,
}

#[derive(Deserialize)]
struct SearchBody {
    tracks: SearchTracks,
}

#[derive(Deserialize)]
struct SearchTracks {
    items: Vec<Option<ApiTrack>>,
}

#[derive(Deserialize)]
struct ApiTrack {
    id: Option<String>,
    name: String,
    #[serde(default)]
    artists: Vec<ApiArtist>,
    album: ApiAlbum,
}

#[derive(Deserialize)]
struct ApiArtist {
    name: String,
}

#[derive(Deserialize)]
struct ApiAlbum {
    name: String,
    #[serde(default)]
    images: Vec<ApiImage>,
}

#[derive(Deserialize)]
struct ApiImage {
    url: String,
}

impl ApiTrack {
    fn into_creator_track(self) -> Option<CreatorTrack> {
        let id = SpotifyTrackId::parse(self.id.as_deref()?).ok()?;
        let cover_url = self.album.images.into_iter().next()?.url;
        let artist = self
            .artists
            .into_iter()
            .map(|a| a.name)
            .collect::<Vec<_>>()
            .join(", ");
        if self.name.is_empty() || artist.is_empty() {
            return None;
        }
        Some(CreatorTrack {
            spotify_track_id: id,
            title: self.name,
            artist,
            album: self.album.name,
            cover_url,
        })
    }
}
