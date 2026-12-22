use std::collections::HashMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct SourceId(String);

impl SourceId {
    pub fn generate() -> Self {
        Self(Uuid::new_v4().to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<String> for SourceId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl fmt::Display for SourceId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// UUID v5 namespace of channel identifiers. Never change it: every stored
/// channel id, and anything that references one, is derived from it.
const CHANNEL_ID_NAMESPACE: Uuid = Uuid::from_u128(0xf20bcb24_f04c_4c84_b881_00000d67c800);

/// Separates the parts hashed into a channel id. Keys may contain it (an M3U URL
/// is arbitrary text), yet the encoding stays unambiguous as long as the source
/// id does not: stored source ids are UUIDs from `SourceId::generate`, and the
/// occurrence is always the last, numeric part, so `source␟key␟occurrence`
/// splits in exactly one way.
const KEY_SEPARATOR: char = '\u{1f}';

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct ChannelId(String);

impl ChannelId {
    /// Deterministic id of a channel, so the same provider channel keeps its id
    /// across syncs. `natural_key` is the provider's identity of the channel within
    /// the source and `occurrence` tells apart channels that share that key.
    pub fn derive(source_id: &SourceId, natural_key: &str, occurrence: usize) -> Self {
        let name = format!("{source_id}{KEY_SEPARATOR}{natural_key}{KEY_SEPARATOR}{occurrence}");
        Self(Uuid::new_v5(&CHANNEL_ID_NAMESPACE, name.as_bytes()).to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Assigns channel ids while a provider normalizes the channels of one source.
/// Channels sharing a natural key are numbered in provider order, so ids stay
/// unique within the source and a key's first channel keeps its id when later
/// duplicates appear or disappear.
pub struct ChannelIdAllocator {
    source_id: SourceId,
    occurrences: HashMap<String, usize>,
}

impl ChannelIdAllocator {
    pub fn new(source_id: SourceId) -> Self {
        Self {
            source_id,
            occurrences: HashMap::new(),
        }
    }

    pub fn allocate(&mut self, natural_key: &str) -> ChannelId {
        let occurrence = self.occurrences.entry(natural_key.to_string()).or_default();
        let id = ChannelId::derive(&self.source_id, natural_key, *occurrence);
        *occurrence += 1;
        id
    }
}

impl From<String> for ChannelId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl fmt::Display for ChannelId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceType {
    M3u,
    Xtream,
}

impl SourceType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::M3u => "m3u",
            Self::Xtream => "xtream",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "m3u" => Some(Self::M3u),
            "xtream" => Some(Self::Xtream),
            _ => None,
        }
    }
}

/// User-editable configuration of a source. Used for both creation and update.
#[derive(Clone, PartialEq, Eq)]
pub struct SourceConfig {
    pub name: String,
    pub source_type: SourceType,
    pub url: String,
    pub username: Option<String>,
    pub password: Option<String>,
}

impl fmt::Debug for SourceConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SourceConfig")
            .field("name", &self.name)
            .field("source_type", &self.source_type)
            .field("url", &self.url)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "[redacted]"))
            .finish()
    }
}

/// A configured IPTV source (M3U playlist or Xtream Codes account).
///
/// TODO: credentials are persisted alongside the source for now. Move them to
/// OS-native secure credential storage in a later task.
#[derive(Clone, PartialEq, Eq)]
pub struct Source {
    pub id: SourceId,
    pub name: String,
    pub source_type: SourceType,
    pub url: String,
    pub username: Option<String>,
    pub password: Option<String>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub last_sync_at: Option<OffsetDateTime>,
}

impl fmt::Debug for Source {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Source")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("source_type", &self.source_type)
            .field("url", &self.url)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "[redacted]"))
            .field("created_at", &self.created_at)
            .field("updated_at", &self.updated_at)
            .field("last_sync_at", &self.last_sync_at)
            .finish()
    }
}

/// Name of a channel its provider left unnamed. Providers use it instead of any
/// fallback built from the stream URL, which may embed credentials and is shown
/// in the channel list.
pub const UNTITLED_CHANNEL_NAME: &str = "Untitled channel";

/// Provider-independent live channel. Both M3U and Xtream normalize into this model.
#[derive(Clone, PartialEq, Eq)]
pub struct Channel {
    pub id: ChannelId,
    pub source_id: SourceId,
    /// Provider identifier: `tvg-id` for M3U, `stream_id` for Xtream.
    pub external_id: Option<String>,
    pub name: String,
    pub logo_url: Option<String>,
    pub group_name: Option<String>,
    pub stream_url: String,
}

/// The stream URL is redacted: Xtream URLs and many M3U URLs embed the account
/// credentials, and debug output ends up in logs and error messages. Add new
/// `Channel` fields here too, unless they may hold secrets.
impl fmt::Debug for Channel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Channel")
            .field("id", &self.id)
            .field("source_id", &self.source_id)
            .field("external_id", &self.external_id)
            .field("name", &self.name)
            .field("logo_url", &self.logo_url)
            .field("group_name", &self.group_name)
            .field("stream_url", &"[redacted]")
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(id: &str) -> SourceId {
        SourceId::from(id.to_string())
    }

    #[test]
    fn derived_channel_id_is_a_stable_uuid_v5() {
        let first = ChannelId::derive(&source("source-1"), "123", 0);
        let second = ChannelId::derive(&source("source-1"), "123", 0);

        assert_eq!(first, second);
        let uuid = Uuid::parse_str(first.as_str()).expect("valid uuid");
        assert_eq!(uuid.get_version_num(), 5);
    }

    #[test]
    fn derived_channel_id_depends_on_source_key_and_occurrence() {
        let base = ChannelId::derive(&source("source-1"), "123", 0);

        assert_ne!(base, ChannelId::derive(&source("source-2"), "123", 0));
        assert_ne!(base, ChannelId::derive(&source("source-1"), "124", 0));
        assert_ne!(base, ChannelId::derive(&source("source-1"), "123", 1));
    }

    #[test]
    fn allocator_numbers_duplicate_keys_in_order() {
        let source_id = source("source-1");
        let mut allocator = ChannelIdAllocator::new(source_id.clone());

        let ids = ["a", "b", "a", "a"].map(|key| allocator.allocate(key));

        assert_eq!(ids[0], ChannelId::derive(&source_id, "a", 0));
        assert_eq!(ids[1], ChannelId::derive(&source_id, "b", 0));
        assert_eq!(ids[2], ChannelId::derive(&source_id, "a", 1));
        assert_eq!(ids[3], ChannelId::derive(&source_id, "a", 2));
    }

    #[test]
    fn allocators_of_the_same_source_agree() {
        let keys = ["a", "b", "a"];
        let mut first = ChannelIdAllocator::new(source("source-1"));
        let mut second = ChannelIdAllocator::new(source("source-1"));

        assert_eq!(
            keys.map(|key| first.allocate(key)),
            keys.map(|key| second.allocate(key))
        );
    }

    #[test]
    fn channel_debug_redacts_the_stream_url() {
        let channel = Channel {
            id: ChannelId::derive(&source("source-1"), "live:123", 0),
            source_id: source("source-1"),
            external_id: Some("123".to_string()),
            name: "BBC One".to_string(),
            logo_url: None,
            group_name: None,
            stream_url: "http://host.example/live/alice/s3cret/123.ts".to_string(),
        };

        let debug = format!("{channel:?}");

        assert!(debug.contains("BBC One"));
        assert!(debug.contains("[redacted]"));
        assert!(!debug.contains("alice"));
        assert!(!debug.contains("s3cret"));
    }
}
