use reqwest::Client;

use crate::iptv::m3u::M3uSource;
use crate::iptv::xtream::XtreamSource;
use crate::iptv::{Channel, IptvError, IptvSource, Source, SourceType};

/// The concrete provider implementation selected for a persisted source.
pub(super) enum Provider {
    M3u(M3uSource),
    Xtream(XtreamSource),
}

impl Provider {
    pub(super) fn for_source(source: &Source, client: Client) -> Result<Self, IptvError> {
        match source.source_type {
            SourceType::M3u => Ok(Self::M3u(M3uSource::new(
                source.id.clone(),
                &source.url,
                client,
            )?)),
            SourceType::Xtream => {
                let username = source.username.as_deref().ok_or_else(|| {
                    IptvError::InvalidSource("Xtream source has no username".to_string())
                })?;
                let password = source.password.as_deref().ok_or_else(|| {
                    IptvError::InvalidSource("Xtream source has no password".to_string())
                })?;
                Ok(Self::Xtream(XtreamSource::new(
                    source.id.clone(),
                    &source.url,
                    username,
                    password,
                    client,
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
