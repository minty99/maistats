//! Minimal client for the read-only maishift API (<https://maimai.shiftpsh.com/developers>).
//!
//! The song database only needs `GET /api/v1/songs` for the two regions, so
//! this client stays small. Each call costs 10 of the app's 120 rate-limit
//! units; the generator runs in CI and publishes to R2, so end users never hit
//! maishift directly.

use std::fmt;
use std::time::Duration;

use eyre::WrapErr;
use reqwest::StatusCode;
use serde::Deserialize;

const API_BASE_URL: &str = "https://maimai.shiftpsh.com/api/v1";
const MAX_ATTEMPTS: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Region {
    Intl,
    Jp,
}

impl Region {
    fn as_str(self) -> &'static str {
        match self {
            Self::Intl => "intl",
            Self::Jp => "jp",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct SongsResponse {
    pub(crate) songs: Vec<ApiSong>,
}

/// One maishift song entry. STANDARD and DX charts of the same title are
/// separate entries.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApiSong {
    pub(crate) title: String,
    pub(crate) artist: Option<String>,
    pub(crate) genre: String,
    #[serde(rename = "type")]
    pub(crate) chart_type: String,
    pub(crate) version: u8,
    pub(crate) jacket_url: Option<String>,
    #[serde(default)]
    pub(crate) title_translations: TitleTranslations,
    pub(crate) charts: Vec<ApiChart>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub(crate) struct TitleTranslations {
    pub(crate) ko: Option<String>,
    pub(crate) en: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApiChart {
    pub(crate) difficulty: String,
    pub(crate) level: String,
    /// Chart constant multiplied by 10 (134 = 13.4).
    pub(crate) internal_level: u16,
}

#[derive(Clone)]
pub(crate) struct MaishiftClient {
    http: reqwest::Client,
    api_key: String,
}

impl fmt::Debug for MaishiftClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MaishiftClient")
            .field("api_key", &"<redacted>")
            .finish()
    }
}

impl MaishiftClient {
    pub(crate) fn new(api_key: String, user_agent: &str) -> eyre::Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(user_agent)
            .timeout(Duration::from_secs(60))
            .build()
            .wrap_err("build maishift http client")?;
        Ok(Self { http, api_key })
    }

    pub(crate) async fn songs(&self, region: Region) -> eyre::Result<SongsResponse> {
        let url = format!("{API_BASE_URL}/songs");
        let mut attempt = 0;
        loop {
            attempt += 1;
            let response = self
                .http
                .get(&url)
                .query(&[("region", region.as_str())])
                .header("X-API-Key", &self.api_key)
                .send()
                .await
                .wrap_err_with(|| format!("request maishift songs ({})", region.as_str()))?;

            let status = response.status();
            if status.is_success() {
                return response
                    .json::<SongsResponse>()
                    .await
                    .wrap_err_with(|| format!("parse maishift songs ({})", region.as_str()));
            }

            let retryable = status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error();
            if retryable && attempt < MAX_ATTEMPTS {
                let wait = retry_after(&response).unwrap_or(Duration::from_secs(2 << attempt));
                tracing::warn!(
                    "maishift songs ({}) returned HTTP {status}; retrying in {}s",
                    region.as_str(),
                    wait.as_secs()
                );
                tokio::time::sleep(wait).await;
                continue;
            }

            let body = response.text().await.unwrap_or_default();
            return Err(eyre::eyre!(
                "maishift songs ({}) failed: HTTP {status} {}",
                region.as_str(),
                error_code(&body)
            ));
        }
    }
}

fn retry_after(response: &reqwest::Response) -> Option<Duration> {
    response
        .headers()
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
        .map(|seconds| Duration::from_secs(seconds.max(1)))
}

fn error_code(body: &str) -> String {
    #[derive(Deserialize)]
    struct ErrorBody {
        error: ErrorDetail,
    }
    #[derive(Deserialize)]
    struct ErrorDetail {
        code: String,
    }
    serde_json::from_str::<ErrorBody>(body)
        .map(|parsed| parsed.error.code)
        .unwrap_or_default()
}
