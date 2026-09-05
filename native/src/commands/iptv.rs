//! Thin Tauri commands over the IPTV core. Handlers validate input, call the
//! service or repositories, and map results into frontend-safe DTOs.

use std::sync::Arc;

use reqwest::Url;
use serde::Serialize;
use tauri::State;
use time::OffsetDateTime;

use crate::db::Database;
use crate::iptv::sync::{SourceSyncService, SyncOutcome, SyncState};
use crate::iptv::{
    with_database, Channel, ChannelId, ChannelRepository, IptvError, IptvErrorKind, Source,
    SourceId, SourceRepository, SourceType,
};

/// Emitted with a `SyncStateChanged` payload whenever a source changes sync state.
pub const SYNC_STATE_CHANGED_EVENT: &str = "iptv://sync-state-changed";

pub struct AppState {
    pub database: Arc<Database>,
    pub sync: Arc<SourceSyncService>,
}

/// Frontend-safe error. Messages never include credentials or authenticated URLs.
#[derive(Debug, Clone, Serialize)]
pub struct CommandError {
    pub kind: IptvErrorKind,
    pub message: String,
}

impl From<IptvError> for CommandError {
    fn from(error: IptvError) -> Self {
        Self {
            kind: error.kind(),
            message: error.to_string(),
        }
    }
}

/// Frontend-facing view of a source. Deliberately omits credentials; the URL is
/// reduced to scheme, host and path so query strings or userinfo never leak.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceSummary {
    pub id: SourceId,
    pub name: String,
    pub source_type: SourceType,
    pub url: String,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_sync_at: Option<OffsetDateTime>,
    pub sync_state: SyncState,
}

impl SourceSummary {
    pub fn from_source(source: &Source, sync_state: SyncState) -> Self {
        Self {
            id: source.id.clone(),
            name: source.name.clone(),
            source_type: source.source_type,
            url: display_url(&source.url),
            last_sync_at: source.last_sync_at,
            sync_state,
        }
    }
}

/// Frontend-facing view of a cached channel. The stream URL is not exposed: for
/// Xtream it embeds the account credentials, and playback is resolved backend-side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChannelSummary {
    pub id: ChannelId,
    pub source_id: SourceId,
    pub external_id: Option<String>,
    pub name: String,
    pub logo_url: Option<String>,
    pub group_name: Option<String>,
}

impl From<Channel> for ChannelSummary {
    fn from(channel: Channel) -> Self {
        Self {
            id: channel.id,
            source_id: channel.source_id,
            external_id: channel.external_id,
            name: channel.name,
            logo_url: channel.logo_url,
            group_name: channel.group_name,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RefreshResult {
    pub channel_count: usize,
    #[serde(with = "time::serde::rfc3339")]
    pub last_sync_at: OffsetDateTime,
}

impl From<SyncOutcome> for RefreshResult {
    fn from(outcome: SyncOutcome) -> Self {
        Self {
            channel_count: outcome.channel_count,
            last_sync_at: outcome.last_sync_at,
        }
    }
}

/// Outcome of one source within a multi-source refresh, tagged like `SyncState`.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum SourceRefreshStatus {
    Success(RefreshResult),
    Error(CommandError),
}

impl From<Result<SyncOutcome, IptvError>> for SourceRefreshStatus {
    fn from(result: Result<SyncOutcome, IptvError>) -> Self {
        match result {
            Ok(outcome) => Self::Success(RefreshResult::from(outcome)),
            Err(error) => Self::Error(CommandError::from(error)),
        }
    }
}

/// Per-source entry of a multi-source refresh.
#[derive(Debug, Clone, Serialize)]
pub struct SourceRefreshSummary {
    pub source_id: SourceId,
    #[serde(flatten)]
    pub status: SourceRefreshStatus,
}

/// Lists configured sources with their runtime sync state. Reads SQLite only.
#[tauri::command]
pub async fn list_sources(state: State<'_, AppState>) -> Result<Vec<SourceSummary>, CommandError> {
    let sources = with_database(&state.database, |database| {
        SourceRepository::new(database).list_sources()
    })
    .await?;

    Ok(sources
        .iter()
        .map(|source| SourceSummary::from_source(source, state.sync.state_of(&source.id)))
        .collect())
}

/// Returns the cached channels of a source immediately, without contacting the provider.
#[tauri::command]
pub async fn list_channels(
    state: State<'_, AppState>,
    source_id: String,
) -> Result<Vec<ChannelSummary>, CommandError> {
    let source_id = parse_source_id(source_id)?;
    let channels = with_database(&state.database, move |database| {
        ChannelRepository::new(database).list_channels_by_source(&source_id)
    })
    .await?;

    Ok(channels.into_iter().map(ChannelSummary::from).collect())
}

/// Refreshes one source now, ignoring the stale threshold.
#[tauri::command]
pub async fn refresh_source(
    state: State<'_, AppState>,
    source_id: String,
) -> Result<RefreshResult, CommandError> {
    let source_id = parse_source_id(source_id)?;
    let outcome = state.sync.refresh_source(&source_id).await?;
    Ok(RefreshResult::from(outcome))
}

/// Refreshes every configured source, ignoring the stale threshold.
#[tauri::command]
pub async fn refresh_all_sources(
    state: State<'_, AppState>,
) -> Result<Vec<SourceRefreshSummary>, CommandError> {
    let summaries = state
        .sync
        .refresh_all_sources()
        .await?
        .into_iter()
        .map(|entry| SourceRefreshSummary {
            source_id: entry.source_id,
            status: SourceRefreshStatus::from(entry.result),
        })
        .collect();
    Ok(summaries)
}

fn parse_source_id(raw: String) -> Result<SourceId, CommandError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(IptvError::InvalidSource("source id is empty".to_string()).into());
    }
    Ok(SourceId::from(trimmed.to_string()))
}

/// Keeps scheme, host, port and path; drops userinfo, query and fragment.
fn display_url(raw: &str) -> String {
    match Url::parse(raw) {
        Ok(url) => {
            let mut safe = url.clone();
            safe.set_query(None);
            safe.set_fragment(None);
            let _ = safe.set_username("");
            let _ = safe.set_password(None);
            safe.to_string()
        }
        Err(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(source_type: SourceType, url: &str) -> Source {
        let now = OffsetDateTime::from_unix_timestamp(1_700_000_000).expect("timestamp");
        Source {
            id: SourceId::from("source-1".to_string()),
            name: "Home".to_string(),
            source_type,
            url: url.to_string(),
            username: Some("alice".to_string()),
            password: Some("s3cret".to_string()),
            created_at: now,
            updated_at: now,
            last_sync_at: Some(now),
        }
    }

    #[test]
    fn source_summary_never_serializes_credentials() {
        let summary = SourceSummary::from_source(
            &source(SourceType::Xtream, "http://xtream.example:8080"),
            SyncState::Idle,
        );

        let json = serde_json::to_value(&summary).expect("serialize");
        let object = json.as_object().expect("object");

        assert!(!object.contains_key("password"));
        assert!(!object.contains_key("username"));
        assert!(!json.to_string().contains("s3cret"));
        assert_eq!(object["source_type"], "xtream");
        assert_eq!(object["sync_state"]["status"], "idle");
        assert_eq!(object["last_sync_at"], "2023-11-14T22:13:20Z");
    }

    #[test]
    fn source_summary_strips_credentials_from_playlist_urls() {
        let summary = SourceSummary::from_source(
            &source(
                SourceType::M3u,
                "http://alice:pw@panel.example/get.php?username=alice&password=s3cret&type=m3u_plus#x",
            ),
            SyncState::Idle,
        );

        assert_eq!(summary.url, "http://panel.example/get.php");
    }

    #[test]
    fn invalid_source_url_renders_empty() {
        assert_eq!(display_url("not a url"), "");
    }

    #[test]
    fn channel_summary_omits_stream_url() {
        let channel = Channel {
            id: ChannelId::from("channel-1".to_string()),
            source_id: SourceId::from("source-1".to_string()),
            external_id: Some("123".to_string()),
            name: "BBC One".to_string(),
            logo_url: None,
            group_name: Some("News".to_string()),
            stream_url: "http://host/live/alice/s3cret/123.ts".to_string(),
        };

        let json = serde_json::to_string(&ChannelSummary::from(channel)).expect("serialize");

        assert!(!json.contains("stream_url"));
        assert!(!json.contains("s3cret"));
    }

    #[test]
    fn source_refresh_summary_serializes_both_outcomes_with_status_tag() {
        let synced_at = OffsetDateTime::from_unix_timestamp(1_700_000_000).expect("timestamp");
        let success = SourceRefreshSummary {
            source_id: SourceId::from("a".to_string()),
            status: SourceRefreshStatus::from(Ok(SyncOutcome {
                channel_count: 2,
                last_sync_at: synced_at,
            })),
        };
        let failure = SourceRefreshSummary {
            source_id: SourceId::from("b".to_string()),
            status: SourceRefreshStatus::from(Err(IptvError::Authentication)),
        };

        let success = serde_json::to_value(&success).expect("serialize");
        let failure = serde_json::to_value(&failure).expect("serialize");

        assert_eq!(success["source_id"], "a");
        assert_eq!(success["status"], "success");
        assert_eq!(success["channel_count"], 2);
        assert_eq!(success["last_sync_at"], "2023-11-14T22:13:20Z");
        assert_eq!(failure["status"], "error");
        assert_eq!(failure["kind"], "authentication");
        assert!(failure["message"].is_string());
    }

    #[test]
    fn parse_source_id_trims_and_rejects_blank_values() {
        assert_eq!(
            parse_source_id("  abc ".to_string())
                .expect("valid")
                .as_str(),
            "abc"
        );
        let error = parse_source_id("   ".to_string()).expect_err("blank id");
        assert_eq!(error.kind, IptvErrorKind::InvalidSource);
    }

    #[test]
    fn sync_state_serializes_with_status_tag() {
        let state = SyncState::Error {
            kind: IptvErrorKind::Network,
            message: "network error: timeout".to_string(),
        };

        let json = serde_json::to_value(&state).expect("serialize");

        assert_eq!(json["status"], "error");
        assert_eq!(json["kind"], "network");
        assert_eq!(json["message"], "network error: timeout");
    }
}
