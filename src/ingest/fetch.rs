use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};

const MAX_BODY: usize = 64 * 1024 * 1024;
const MAX_ATTEMPTS: usize = 3;

/// Build the HTTP client used by the ingestion jobs.
pub fn client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent("spectrums/0.1")
        .timeout(Duration::from_secs(30))
        .https_only(true)
        .build()
        .context("build HTTP client")
}

/// Fetch an HTTPS resource, retrying transient failures a small, fixed number of times.
pub async fn get(client: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    bounded_get(client, url, MAX_BODY).await
}
pub async fn get_large(client: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    bounded_get(client, url, 256 * 1024 * 1024).await
}
async fn bounded_get(client: &reqwest::Client, url: &str, limit: usize) -> Result<Vec<u8>> {
    let parsed = reqwest::Url::parse(url).context("invalid URL")?;
    ensure!(parsed.scheme() == "https", "only HTTPS URLs are allowed");

    let mut last_error = None;
    'attempts: for attempt in 0..MAX_ATTEMPTS {
        let mut response = match client.get(parsed.clone()).send().await {
            Ok(response) => response,
            Err(error) => {
                last_error = Some(anyhow::Error::new(error).context("HTTP request failed"));
                if attempt + 1 < MAX_ATTEMPTS {
                    backoff(attempt).await;
                    continue;
                }
                break;
            }
        };

        ensure!(
            response.url().scheme() == "https",
            "redirected to a non-HTTPS URL"
        );
        let status = response.status();
        let retryable =
            status == reqwest::StatusCode::TOO_MANY_REQUESTS || status.is_server_error();
        if !status.is_success() {
            if retryable && attempt + 1 < MAX_ATTEMPTS {
                backoff(attempt).await;
                continue;
            }
            // Keep the typed HTTP status for the Senate fallback, even through context.
            response
                .error_for_status_ref()
                .with_context(|| format!("HTTP GET {url}"))?;
            bail!("HTTP GET {url} returned {status}");
        }
        if response
            .content_length()
            .is_some_and(|size| size > limit as u64)
        {
            bail!("response from {url} exceeds {limit} bytes");
        }

        let mut body = Vec::new();
        loop {
            let chunk = match response.chunk().await {
                Ok(chunk) => chunk,
                Err(error) => {
                    last_error = Some(anyhow::Error::new(error).context("read HTTP response"));
                    if attempt + 1 < MAX_ATTEMPTS {
                        backoff(attempt).await;
                        continue 'attempts;
                    }
                    return Err(last_error.expect("response read error was recorded"));
                }
            };
            let Some(chunk) = chunk else { break };
            if body.len().saturating_add(chunk.len()) > limit {
                bail!("response from {url} exceeds {limit} bytes");
            }
            body.extend_from_slice(&chunk);
        }
        return Ok(body);
    }

    Err(last_error.unwrap_or_else(|| anyhow::anyhow!("HTTP GET {url} failed")))
}

/// Return the official XML URL for a House or Senate roll call.
pub fn roll_url(chamber: &str, year: i32, number: i32) -> String {
    if chamber.eq_ignore_ascii_case("house") {
        format!("https://clerk.house.gov/evs/{year}/roll{number:03}.xml")
    } else {
        // Senate's LIS path uses the Congress and session, while callers identify
        // a roll by its calendar year.  Congress 1 began in 1789.
        let congress = (year - 1789) / 2 + 1;
        let session = (year - 1789) % 2 + 1;
        format!(
            "https://www.senate.gov/legislative/LIS/roll_call_votes/vote{congress}{session}/vote_{congress}_{session}_{number:05}.xml"
        )
    }
}

async fn backoff(attempt: usize) {
    let millis = 100_u64.saturating_mul(1_u64 << attempt.min(5));
    tokio::time::sleep(Duration::from_millis(millis)).await;
}

pub fn member_url(which: &str) -> String {
    format!("https://unitedstates.github.io/congress-legislators/legislators-{which}.json")
}

#[cfg(test)]
mod tests {
    use super::{member_url, roll_url};

    #[test]
    fn builds_official_roll_urls() {
        assert_eq!(
            roll_url("house", 2027, 1),
            "https://clerk.house.gov/evs/2027/roll001.xml"
        );
        assert_eq!(
            roll_url("senate", 2027, 1),
            "https://www.senate.gov/legislative/LIS/roll_call_votes/vote1201/vote_120_1_00001.xml"
        );
        assert_eq!(
            roll_url("senate", 2028, 1),
            "https://www.senate.gov/legislative/LIS/roll_call_votes/vote1202/vote_120_2_00001.xml"
        );
        assert_eq!(
            roll_url("house", 2024, 114),
            "https://clerk.house.gov/evs/2024/roll114.xml"
        );
        assert_eq!(
            roll_url("house", 2024, 5),
            "https://clerk.house.gov/evs/2024/roll005.xml"
        );
        assert_eq!(
            roll_url("senate", 2024, 154),
            "https://www.senate.gov/legislative/LIS/roll_call_votes/vote1182/vote_118_2_00154.xml"
        );
    }

    #[test]
    fn builds_member_urls() {
        assert_eq!(
            member_url("current"),
            "https://unitedstates.github.io/congress-legislators/legislators-current.json"
        );
        assert_eq!(
            member_url("historical"),
            "https://unitedstates.github.io/congress-legislators/legislators-historical.json"
        );
    }
}
