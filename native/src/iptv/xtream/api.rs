//! Xtream Codes `player_api.php` client and response DTOs. These types mirror the
//! provider's JSON and must never be used as Vela domain models.

use reqwest::{Client, StatusCode, Url};
use serde::de::DeserializeOwned;
use serde::Deserialize;

use crate::iptv::IptvError;

#[derive(Debug, Clone, Deserialize)]
pub struct LiveCategory {
    #[serde(deserialize_with = "deserialize_id")]
    pub category_id: String,
    pub category_name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LiveStream {
    #[serde(deserialize_with = "deserialize_id")]
    pub stream_id: String,
    pub name: String,
    #[serde(default, deserialize_with = "deserialize_optional_text")]
    pub stream_icon: Option<String>,
    #[serde(default, deserialize_with = "deserialize_optional_id")]
    pub category_id: Option<String>,
}

/// Xtream servers return identifiers inconsistently as numbers or strings.
#[derive(Deserialize)]
#[serde(untagged)]
enum RawId {
    Number(i64),
    Text(String),
}

impl From<RawId> for String {
    fn from(value: RawId) -> Self {
        match value {
            RawId::Number(number) => number.to_string(),
            RawId::Text(text) => text,
        }
    }
}

fn deserialize_id<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    RawId::deserialize(deserializer).map(String::from)
}

fn deserialize_optional_id<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    let value = Option::<RawId>::deserialize(deserializer)?;
    Ok(value.map(String::from).filter(|id| !id.is_empty()))
}

fn deserialize_optional_text<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    let value = Option::<String>::deserialize(deserializer)?;
    Ok(value.filter(|text| !text.is_empty()))
}

pub struct XtreamClient {
    base_url: Url,
    username: String,
    password: String,
    client: Client,
}

impl XtreamClient {
    pub fn new(
        server_url: &str,
        username: &str,
        password: &str,
        client: Client,
    ) -> Result<Self, IptvError> {
        let mut base_url = Url::parse(server_url)
            .map_err(|error| IptvError::InvalidSource(format!("invalid server URL: {error}")))?;
        if !matches!(base_url.scheme(), "http" | "https") || base_url.host().is_none() {
            return Err(IptvError::InvalidSource(
                "server URL must be an http or https address".to_string(),
            ));
        }
        if !base_url.path().ends_with('/') {
            let path = format!("{}/", base_url.path());
            base_url.set_path(&path);
        }
        if username.is_empty() || password.is_empty() {
            return Err(IptvError::InvalidSource(
                "Xtream sources require a username and a password".to_string(),
            ));
        }

        Ok(Self {
            base_url,
            username: username.to_string(),
            password: password.to_string(),
            client,
        })
    }

    pub async fn live_categories(&self) -> Result<Vec<LiveCategory>, IptvError> {
        self.player_api("get_live_categories").await
    }

    pub async fn live_streams(&self) -> Result<Vec<LiveStream>, IptvError> {
        self.player_api("get_live_streams").await
    }

    /// Builds the MPEG-TS playback URL of a live stream. The URL embeds the
    /// account credentials and must never be logged.
    pub fn live_stream_url(&self, stream_id: &str) -> Result<String, IptvError> {
        let relative = format!("live/{}/{}/{stream_id}.ts", self.username, self.password);
        self.base_url
            .join(&relative)
            .map(String::from)
            .map_err(|error| IptvError::Unknown(format!("cannot build stream URL: {error}")))
    }

    async fn player_api<T: DeserializeOwned>(&self, action: &str) -> Result<T, IptvError> {
        let mut url = self
            .base_url
            .join("player_api.php")
            .map_err(|error| IptvError::Unknown(format!("cannot build API URL: {error}")))?;
        url.query_pairs_mut()
            .append_pair("username", &self.username)
            .append_pair("password", &self.password)
            .append_pair("action", action);

        log::debug!("Requesting Xtream action {action}");
        let response = self.client.get(url).send().await?;
        let status = response.status();
        if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            return Err(IptvError::Authentication);
        }
        if !status.is_success() {
            return Err(IptvError::Network(format!(
                "Xtream {action} request failed with HTTP status {status}"
            )));
        }

        let body = response.text().await?;
        parse_response(action, &body)
    }
}

/// Some servers answer failed authentication with HTTP 200 and a `user_info`
/// object instead of the requested list.
fn parse_response<T: DeserializeOwned>(action: &str, body: &str) -> Result<T, IptvError> {
    let value: serde_json::Value = serde_json::from_str(body)
        .map_err(|error| IptvError::Parsing(format!("invalid Xtream {action} JSON: {error}")))?;

    if value.get("user_info").is_some() {
        return Err(IptvError::Authentication);
    }

    serde_json::from_value(value)
        .map_err(|error| IptvError::Parsing(format!("unexpected Xtream {action} payload: {error}")))
}

#[cfg(test)]
pub(super) fn parse_live_streams(body: &str) -> Result<Vec<LiveStream>, IptvError> {
    parse_response("get_live_streams", body)
}

#[cfg(test)]
pub(super) fn parse_live_categories(body: &str) -> Result<Vec<LiveCategory>, IptvError> {
    parse_response("get_live_categories", body)
}
