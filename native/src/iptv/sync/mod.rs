mod management;
mod provider;
mod stale;
mod state;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use reqwest::Client;

use crate::db::{self, Database};

use super::{with_database, ChannelRepository, IptvError, Source, SourceId, SourceRepository};

use provider::Provider;

pub use stale::{is_stale, STALE_AFTER};
pub use state::{SyncOutcome, SyncState, SyncStateChanged};

/// Upper bound for a single provider request so a refresh never hangs forever.
const HTTP_TIMEOUT: Duration = Duration::from_secs(30);

type StateListener = Box<dyn Fn(SyncStateChanged) + Send + Sync>;

/// Orchestrates source refreshes: load the source, pick the provider, fetch and
/// normalize channels, replace the cache transactionally, and record the sync time.
/// At most one refresh runs per source at any time; different sources run concurrently.
pub struct SourceSyncService {
    database: Arc<Database>,
    client: Client,
    states: Mutex<HashMap<SourceId, SyncState>>,
    on_state_change: StateListener,
}

impl SourceSyncService {
    pub fn new(
        database: Arc<Database>,
        on_state_change: impl Fn(SyncStateChanged) + Send + Sync + 'static,
    ) -> Result<Self, IptvError> {
        let client = Client::builder()
            .timeout(HTTP_TIMEOUT)
            .build()
            .map_err(|error| IptvError::Unknown(format!("cannot build HTTP client: {error}")))?;
        Ok(Self {
            database,
            client,
            states: Mutex::new(HashMap::new()),
            on_state_change: Box::new(on_state_change),
        })
    }

    /// Current runtime state of a source. Sources never refreshed this session are `Idle`.
    pub fn state_of(&self, source_id: &SourceId) -> SyncState {
        self.lock_states()
            .get(source_id)
            .cloned()
            .unwrap_or(SyncState::Idle)
    }

    /// Refreshes a source regardless of its staleness. Fails with `AlreadyRefreshing`
    /// when a refresh for the same source is in flight; no second fetch is started.
    pub async fn refresh_source(&self, source_id: &SourceId) -> Result<SyncOutcome, IptvError> {
        let source = {
            let source_id = source_id.clone();
            with_database(&self.database, move |database| {
                SourceRepository::new(database).get_source(&source_id)
            })
            .await?
            .ok_or(IptvError::SourceNotFound)?
        };

        let guard = self.begin_refresh(source_id)?;
        log::info!("Starting IPTV source refresh: {source_id}");

        let result = self.run_refresh(source).await;
        match &result {
            Ok(outcome) => {
                log::info!(
                    "IPTV source refresh completed: {source_id}, {} channels",
                    outcome.channel_count
                );
                guard.finish(SyncState::Success {
                    channel_count: outcome.channel_count,
                    last_sync_at: outcome.last_sync_at,
                });
            }
            Err(error) => {
                log::warn!(
                    "IPTV source refresh failed: {source_id}, {:?}: {error}",
                    error.kind()
                );
                guard.finish(SyncState::failed(error));
            }
        }
        result
    }

    /// Refreshes every configured source regardless of staleness. Fails only when
    /// the source list cannot be read; per-source outcomes are reported individually.
    pub async fn refresh_all_sources(
        self: &Arc<Self>,
    ) -> Result<Vec<SourceRefreshResult>, IptvError> {
        let sources = with_database(&self.database, |database| {
            SourceRepository::new(database).list_sources()
        })
        .await?;

        Ok(self
            .refresh_sources(sources.into_iter().map(|source| source.id).collect())
            .await)
    }

    /// Refreshes the given sources concurrently. A failure in one source never
    /// affects the others; each result is reported individually.
    pub(super) async fn refresh_sources(
        self: &Arc<Self>,
        source_ids: Vec<SourceId>,
    ) -> Vec<SourceRefreshResult> {
        let handles = source_ids
            .into_iter()
            .map(|source_id| {
                let service = Arc::clone(self);
                tokio::spawn(async move {
                    let result = service.refresh_source(&source_id).await;
                    SourceRefreshResult { source_id, result }
                })
            })
            .collect::<Vec<_>>();

        let mut results = Vec::with_capacity(handles.len());
        for handle in handles {
            match handle.await {
                Ok(result) => results.push(result),
                Err(error) => log::error!("IPTV source refresh task failed: {error}"),
            }
        }
        results
    }

    async fn run_refresh(&self, source: Source) -> Result<SyncOutcome, IptvError> {
        let source_id = source.id.clone();
        let provider = Provider::for_source(&source, self.client.clone())?;
        let channels = provider.fetch_channels().await?;
        let channel_count = channels.len();

        // Cache and last_sync_at move forward together, or not at all.
        let last_sync_at = with_database(&self.database, move |database| {
            database.transaction(|connection| {
                ChannelRepository::with_connection(connection)
                    .replace_channels_for_source(&source_id, &channels)?;
                let synced_at = db::now();
                SourceRepository::with_connection(connection)
                    .update_last_sync(&source_id, synced_at)?;
                Ok(synced_at)
            })
        })
        .await?;

        Ok(SyncOutcome {
            channel_count,
            last_sync_at,
        })
    }

    fn begin_refresh(&self, source_id: &SourceId) -> Result<RefreshGuard<'_>, IptvError> {
        {
            let mut states = self.lock_states();
            if states.get(source_id).is_some_and(SyncState::is_refreshing) {
                log::info!("IPTV source already refreshing: {source_id}");
                return Err(IptvError::AlreadyRefreshing);
            }
            states.insert(source_id.clone(), SyncState::Refreshing);
        }
        self.notify(source_id, SyncState::Refreshing);

        Ok(RefreshGuard {
            service: self,
            source_id: source_id.clone(),
            is_finished: false,
        })
    }

    fn set_state(&self, source_id: &SourceId, state: SyncState) {
        self.lock_states().insert(source_id.clone(), state.clone());
        self.notify(source_id, state);
    }

    fn notify(&self, source_id: &SourceId, state: SyncState) {
        (self.on_state_change)(SyncStateChanged {
            source_id: source_id.clone(),
            state,
        });
    }

    fn lock_states(&self) -> std::sync::MutexGuard<'_, HashMap<SourceId, SyncState>> {
        self.states
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Outcome of one source within a multi-source refresh.
#[derive(Debug)]
pub struct SourceRefreshResult {
    pub source_id: SourceId,
    pub result: Result<SyncOutcome, IptvError>,
}

/// Holds the `Refreshing` slot of a source. Dropping it without `finish` (for
/// example when the runtime shuts down mid-refresh) releases the slot as `Idle`.
struct RefreshGuard<'a> {
    service: &'a SourceSyncService,
    source_id: SourceId,
    is_finished: bool,
}

impl RefreshGuard<'_> {
    fn finish(mut self, state: SyncState) {
        self.is_finished = true;
        self.service.set_state(&self.source_id, state);
    }
}

impl Drop for RefreshGuard<'_> {
    fn drop(&mut self) {
        if !self.is_finished {
            self.service.set_state(&self.source_id, SyncState::Idle);
        }
    }
}
