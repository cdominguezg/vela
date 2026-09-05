use reqwest::Client;

use crate::iptv::m3u::M3uSource;
use crate::iptv::xtream::XtreamSource;
use crate::iptv::{Channel, IptvError, IptvSource, Source, SourceConfig, SourceId, SourceType};

/// The concrete provider implementation selected for a persisted source.
pub(super) enum Provider {
    M3u(M3uSource),
    Xtream(XtreamSource),
}

impl Provider {
    pub(super) fn for_source(source: &Source, client: Client) -> Result<Self, IptvError> {
        Self::build(
            source.id.clone(),
            source.source_type,
            &source.url,
            source.username.as_deref(),
            source.password.as_deref(),
            client,
        )
    }

    /// Builds a provider for a configuration that is not persisted yet (or not yet
    /// updated), so it can be validated by fetching before saving.
    pub(super) fn for_config(
        source_id: SourceId,
        config: &SourceConfig,
        client: Client,
    ) -> Result<Self, IptvError> {
        Self::build(
            source_id,
            config.source_type,
            &config.url,
            config.username.as_deref(),
            config.password.as_deref(),
            client,
        )
    }

    fn build(
        source_id: SourceId,
        source_type: SourceType,
        url: &str,
        username: Option<&str>,
        password: Option<&str>,
        client: Client,
    ) -> Result<Self, IptvError> {
        match source_type {
            SourceType::M3u => Ok(Self::M3u(M3uSource::new(source_id, url, client)?)),
            SourceType::Xtream => {
                let username = username.ok_or_else(|| {
                    IptvError::InvalidSource("Xtream source has no username".to_string())
                })?;
                let password = password.ok_or_else(|| {
                    IptvError::InvalidSource("Xtream source has no password".to_string())
                })?;
                Ok(Self::Xtream(XtreamSource::new(
                    source_id, url, username, password, client,
                )?))
            }
        }
    }

    pub(super) async fn fetch_channels(&self) -> Result<Vec<Channel>, IptvError> {
        match self {
            Self::M3u(source) => source.fetch_channels().await,
            Self::Xtream(source) => source.fetch_channels().await,
        }
    }
}
