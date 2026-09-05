use std::sync::Arc;
use std::time::Duration;

use time::OffsetDateTime;

use crate::iptv::{with_database, SourceRepository};

use super::SourceSyncService;

/// A source whose last successful sync is at least this old is refreshed on startup.
pub const STALE_AFTER: Duration = Duration::from_secs(15 * 60);

/// A source is stale when it never synced or its last sync is `STALE_AFTER` or older.
pub fn is_stale(last_sync_at: Option<OffsetDateTime>, now: OffsetDateTime) -> bool {
    match last_sync_at {
        None => true,
        Some(last_sync_at) => now - last_sync_at >= STALE_AFTER,
    }
}

impl SourceSyncService {
    /// Refreshes every stale source concurrently, isolating failures per source.
    /// Fresh sources are skipped. Intended for application startup.
    pub async fn refresh_stale_sources(self: &Arc<Self>, now: OffsetDateTime) {
        let sources = match with_database(&self.database, |database| {
            SourceRepository::new(database).list_sources()
        })
        .await
        {
            Ok(sources) => sources,
            Err(error) => {
                log::error!("Cannot list IPTV sources for startup refresh: {error}");
                return;
            }
        };

        let stale_ids = sources
            .into_iter()
            .filter(|source| {
                let is_stale = is_stale(source.last_sync_at, now);
                if !is_stale {
                    log::info!("Skipping fresh IPTV source: {}", source.id);
                }
                is_stale
            })
            .map(|source| source.id)
            .collect::<Vec<_>>();

        self.refresh_sources(stale_ids).await;
    }
}

#[cfg(test)]
mod tests {
    use time::macros::datetime;

    use super::*;

    const NOW: OffsetDateTime = datetime!(2026-09-05 12:00:00 UTC);

    #[test]
    fn never_synced_source_is_stale() {
        assert!(is_stale(None, NOW));
    }

    #[test]
    fn source_synced_five_minutes_ago_is_fresh() {
        assert!(!is_stale(Some(NOW - Duration::from_secs(5 * 60)), NOW));
    }

    #[test]
    fn source_synced_just_under_threshold_is_fresh() {
        assert!(!is_stale(
            Some(NOW - Duration::from_secs(14 * 60 + 59)),
            NOW
        ));
    }

    #[test]
    fn source_synced_exactly_at_threshold_is_stale() {
        assert!(is_stale(Some(NOW - STALE_AFTER), NOW));
    }

    #[test]
    fn source_synced_one_hour_ago_is_stale() {
        assert!(is_stale(Some(NOW - Duration::from_secs(60 * 60)), NOW));
    }
}
