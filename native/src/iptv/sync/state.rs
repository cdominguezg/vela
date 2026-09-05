use serde::Serialize;
use time::OffsetDateTime;

use crate::iptv::{IptvError, IptvErrorKind, SourceId};

/// Runtime synchronization state of a source. `Success` and `Error` describe the
/// last completed refresh and stay until the next one starts; nothing is persisted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum SyncState {
    Idle,
    Refreshing,
    Success {
        channel_count: usize,
        #[serde(with = "time::serde::rfc3339")]
        last_sync_at: OffsetDateTime,
    },
    Error {
        kind: IptvErrorKind,
        message: String,
    },
}

impl SyncState {
    pub fn is_refreshing(&self) -> bool {
        matches!(self, Self::Refreshing)
    }

    pub(super) fn failed(error: &IptvError) -> Self {
        Self::Error {
            kind: error.kind(),
            message: error.to_string(),
        }
    }
}

/// Result of a completed refresh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncOutcome {
    pub channel_count: usize,
    pub last_sync_at: OffsetDateTime,
}

/// Notification emitted every time the state of a source changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SyncStateChanged {
    pub source_id: SourceId,
    pub state: SyncState,
}
