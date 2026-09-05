mod parser;

use reqwest::{Client, StatusCode, Url};

use super::{Channel, IptvError, IptvSource, SourceId};

pub use parser::parse_playlist;

/// Remote M3U/M3U8 playlist source.
pub struct M3uSource {
    source_id: SourceId,
    url: Url,
    client: Client,
}

impl M3uSource {
    pub fn new(source_id: SourceId, url: &str, client: Client) -> Result<Self, IptvError> {
        let url = Url::parse(url)
            .map_err(|error| IptvError::InvalidSource(format!("invalid playlist URL: {error}")))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(IptvError::InvalidSource(
                "playlist URL must use http or https".to_string(),
            ));
        }
        Ok(Self {
            source_id,
            url,
            client,
        })
    }
}

impl IptvSource for M3uSource {
    async fn fetch_channels(&self) -> Result<Vec<Channel>, IptvError> {
        log::info!("Loading M3U source {}", self.source_id);

        let response = self.client.get(self.url.clone()).send().await?;
        let status = response.status();
        if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            return Err(IptvError::Authentication);
        }
        if !status.is_success() {
            return Err(IptvError::Network(format!(
                "playlist request failed with HTTP status {status}"
            )));
        }

        let body = response.text().await?;
        let channels = parse_playlist(&body, &self.source_id)?;
        log::info!(
            "M3U playlist parsed for source {}: imported {} channels",
            self.source_id,
            channels.len()
        );
        Ok(channels)
    }
}
