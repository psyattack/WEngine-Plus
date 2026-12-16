use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, ACCEPT_LANGUAGE, COOKIE, RETRY_AFTER, USER_AGENT};
use std::time::Duration;

/// A failed Steam HTTP request. The message stays the same text the rest of
/// the daemon classifies (`Steam returned HTTP <status> for <url>`); a
/// rate-limited response additionally carries the server's `Retry-After`
/// hint (whole seconds, bounded) so routes can tell the overlay when retrying
/// makes sense.
#[derive(Debug)]
pub struct FetchError {
    pub message: String,
    pub retry_after_secs: Option<u64>,
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for FetchError {}

pub struct SteamClient {
    client: reqwest::Client,
}

impl SteamClient {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_default();

        Self { client }
    }

    pub async fn fetch_html(&self, url: &str, cookie_header: &str) -> anyhow::Result<String> {
        let mut headers = HeaderMap::new();
        headers.insert(
            USER_AGENT,
            HeaderValue::from_static(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
            ),
        );
        headers.insert(
            ACCEPT,
            HeaderValue::from_static(
                "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8",
            ),
        );
        headers.insert(
            ACCEPT_LANGUAGE,
            HeaderValue::from_static("en-US,en;q=0.9,ru;q=0.8"),
        );
        if let Ok(val) = HeaderValue::from_str(cookie_header) {
            headers.insert(COOKIE, val);
        }

        let resp = self.client.get(url).headers(headers).send().await?;
        let status = resp.status();
        if !status.is_success() {
            let retry_after_secs = if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                resp.headers()
                    .get(RETRY_AFTER)
                    .and_then(|value| value.to_str().ok())
                    .and_then(|value| value.trim().parse::<u64>().ok())
                    .map(|secs| secs.clamp(1, 600))
            } else {
                None
            };
            return Err(FetchError {
                message: format!("Steam returned HTTP {status} for {url}"),
                retry_after_secs,
            }
            .into());
        }

        let html = resp.text().await?;
        Ok(html)
    }
}
