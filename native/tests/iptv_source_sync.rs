mod support;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use time::OffsetDateTime;
use vela_lib::db::Database;
use vela_lib::iptv::sync::{SourceSyncService, SyncState, SyncStateChanged};
use vela_lib::iptv::{
    Channel, ChannelId, ChannelRepository, IptvError, IptvErrorKind, Source, SourceConfig,
    SourceId, SourceRepository, SourceType,
};

use support::Response;

const PLAYLIST: &str = concat!(
    "#EXTM3U\n",
    "#EXTINF:-1 tvg-id=\"bbc1.uk\" group-title=\"UK\",BBC One\nhttp://provider.example/live/123\n",
    "#EXTINF:-1 group-title=\"UK\",BBC Two\nhttp://provider.example/live/124\n",
);

const SLOW_RESPONSE: Duration = Duration::from_millis(300);

/// Counts requests per path and serves playlists, failures, or slow responses.
#[derive(Clone, Default)]
struct Hits(Arc<Mutex<HashMap<String, usize>>>);

impl Hits {
    fn record(&self, target: &str) {
        *self
            .0
            .lock()
            .expect("hits lock")
            .entry(target.to_string())
            .or_default() += 1;
    }

    fn of(&self, target: &str) -> usize {
        self.0
            .lock()
            .expect("hits lock")
            .get(target)
            .copied()
            .unwrap_or_default()
    }
}

fn route(target: &str) -> Response {
    match target {
        "/fail.m3u" => Response::status(500),
        "/slow.m3u" | "/slow-b.m3u" => Response::ok(PLAYLIST).with_delay(SLOW_RESPONSE),
        _ => Response::ok(PLAYLIST),
    }
}

struct Harness {
    database: Arc<Database>,
    service: Arc<SourceSyncService>,
    events: Arc<Mutex<Vec<SyncStateChanged>>>,
    hits: Hits,
    base_url: String,
}

impl Harness {
    async fn start() -> Self {
        let hits = Hits::default();
        let server = {
            let hits = hits.clone();
            support::start(move |target| {
                hits.record(target);
                route(target)
            })
            .await
        };
        let database = Arc::new(Database::open_in_memory().expect("database"));
        let events = Arc::new(Mutex::new(Vec::new()));
        let service = {
            let events = Arc::clone(&events);
            Arc::new(
                SourceSyncService::new(Arc::clone(&database), move |change| {
                    events.lock().expect("events lock").push(change);
                })
                .expect("service"),
            )
        };
        Self {
            database,
            service,
            events,
            hits,
            base_url: server.base_url,
        }
    }

    fn add_m3u_source(&self, path: &str) -> Source {
        SourceRepository::new(&self.database)
            .create_source(SourceConfig {
                name: path.to_string(),
                source_type: SourceType::M3u,
                url: format!("{}{path}", self.base_url),
                username: None,
                password: None,
            })
            .expect("create source")
    }

    fn set_last_sync(&self, source_id: &SourceId, at: OffsetDateTime) {
        SourceRepository::new(&self.database)
            .update_last_sync(source_id, at)
            .expect("update last sync");
    }

    fn seed_channels(&self, source_id: &SourceId, names: &[&str]) -> Vec<Channel> {
        let channels = names
            .iter()
            .map(|name| Channel {
                id: ChannelId::generate(),
                source_id: source_id.clone(),
                external_id: None,
                name: name.to_string(),
                logo_url: None,
                group_name: None,
                stream_url: format!("http://old.example/{name}"),
            })
            .collect::<Vec<_>>();
        ChannelRepository::new(&self.database)
            .replace_channels_for_source(source_id, &channels)
            .expect("seed channels");
        channels
    }

    fn source(&self, source_id: &SourceId) -> Source {
        SourceRepository::new(&self.database)
            .get_source(source_id)
            .expect("get source")
            .expect("source exists")
    }

    fn channels(&self, source_id: &SourceId) -> Vec<Channel> {
        ChannelRepository::new(&self.database)
            .list_channels_by_source(source_id)
            .expect("list channels")
    }

    fn states_for(&self, source_id: &SourceId) -> Vec<SyncState> {
        self.events
            .lock()
            .expect("events lock")
            .iter()
            .filter(|change| &change.source_id == source_id)
            .map(|change| change.state.clone())
            .collect()
    }

    async fn wait_until_refreshing(&self, source_id: &SourceId) {
        for _ in 0..400 {
            if self.service.state_of(source_id).is_refreshing() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("source {source_id} never entered Refreshing");
    }
}

fn now() -> OffsetDateTime {
    OffsetDateTime::now_utc()
        .replace_nanosecond(0)
        .expect("whole seconds")
}

#[tokio::test]
async fn successful_refresh_replaces_cache_and_updates_last_sync() {
    let harness = Harness::start().await;
    let source = harness.add_m3u_source("/list.m3u");
    harness.seed_channels(&source.id, &["Old"]);
    let before = now();

    let outcome = harness
        .service
        .refresh_source(&source.id)
        .await
        .expect("refresh succeeds");

    assert_eq!(outcome.channel_count, 2);
    let names: Vec<_> = harness
        .channels(&source.id)
        .into_iter()
        .map(|channel| channel.name)
        .collect();
    assert_eq!(names, vec!["BBC One", "BBC Two"]);
    let stored = harness.source(&source.id);
    assert_eq!(stored.last_sync_at, Some(outcome.last_sync_at));
    assert!(outcome.last_sync_at >= before);
    assert_eq!(
        harness.service.state_of(&source.id),
        SyncState::Success {
            channel_count: 2,
            last_sync_at: outcome.last_sync_at,
        }
    );
    assert_eq!(
        harness.states_for(&source.id),
        vec![
            SyncState::Refreshing,
            SyncState::Success {
                channel_count: 2,
                last_sync_at: outcome.last_sync_at,
            },
        ]
    );
}

#[tokio::test]
async fn failed_refresh_keeps_old_cache_and_last_sync() {
    let harness = Harness::start().await;
    let source = harness.add_m3u_source("/fail.m3u");
    let old_channels = harness.seed_channels(&source.id, &["Old A", "Old B"]);
    let previous_sync = now() - Duration::from_secs(60 * 60);
    harness.set_last_sync(&source.id, previous_sync);

    let result = harness.service.refresh_source(&source.id).await;

    assert!(matches!(result, Err(IptvError::Network(_))));
    assert_eq!(harness.channels(&source.id), old_channels);
    assert_eq!(harness.source(&source.id).last_sync_at, Some(previous_sync));
    let state = harness.service.state_of(&source.id);
    assert!(!state.is_refreshing());
    assert!(matches!(
        state,
        SyncState::Error {
            kind: IptvErrorKind::Network,
            ..
        }
    ));
    let states = harness.states_for(&source.id);
    assert_eq!(states.len(), 2);
    assert_eq!(states[0], SyncState::Refreshing);
    assert!(matches!(states[1], SyncState::Error { .. }));
}

#[tokio::test]
async fn misconfigured_xtream_source_fails_without_network() {
    let harness = Harness::start().await;
    let source = SourceRepository::new(&harness.database)
        .create_source(SourceConfig {
            name: "No credentials".to_string(),
            source_type: SourceType::Xtream,
            url: harness.base_url.clone(),
            username: None,
            password: None,
        })
        .expect("create source");

    let result = harness.service.refresh_source(&source.id).await;

    assert!(matches!(result, Err(IptvError::InvalidSource(_))));
    assert_eq!(harness.hits.0.lock().expect("hits lock").len(), 0);
}

#[tokio::test]
async fn refreshing_unknown_source_fails_without_state_changes() {
    let harness = Harness::start().await;
    let unknown = SourceId::from("missing".to_string());

    let result = harness.service.refresh_source(&unknown).await;

    assert!(matches!(result, Err(IptvError::SourceNotFound)));
    assert!(harness.states_for(&unknown).is_empty());
    assert_eq!(harness.service.state_of(&unknown), SyncState::Idle);
}

#[tokio::test]
async fn second_refresh_of_same_source_is_rejected_while_in_flight() {
    let harness = Harness::start().await;
    let source = harness.add_m3u_source("/slow.m3u");

    let first = {
        let service = Arc::clone(&harness.service);
        let source_id = source.id.clone();
        tokio::spawn(async move { service.refresh_source(&source_id).await })
    };
    harness.wait_until_refreshing(&source.id).await;

    let second = harness.service.refresh_source(&source.id).await;
    assert!(matches!(second, Err(IptvError::AlreadyRefreshing)));

    let first = first.await.expect("task").expect("first refresh succeeds");
    assert_eq!(first.channel_count, 2);
    assert_eq!(harness.hits.of("/slow.m3u"), 1);
    assert_eq!(
        harness.states_for(&source.id),
        vec![
            SyncState::Refreshing,
            SyncState::Success {
                channel_count: 2,
                last_sync_at: first.last_sync_at,
            },
        ]
    );
}

#[tokio::test]
async fn different_sources_refresh_concurrently() {
    let harness = Harness::start().await;
    let source_a = harness.add_m3u_source("/slow.m3u");
    let source_b = harness.add_m3u_source("/slow-b.m3u");

    let all = {
        let service = Arc::clone(&harness.service);
        tokio::spawn(async move { service.refresh_all_sources().await })
    };
    // Both sources enter Refreshing while the server holds their responses, so the
    // fetches overlap instead of running one after the other.
    harness.wait_until_refreshing(&source_a.id).await;
    harness.wait_until_refreshing(&source_b.id).await;

    let results = all.await.expect("task").expect("sources listed");
    assert_eq!(results.len(), 2);
    assert!(results.iter().all(|entry| entry.result.is_ok()));
    assert_eq!(harness.hits.of("/slow.m3u"), 1);
    assert_eq!(harness.hits.of("/slow-b.m3u"), 1);
}

#[tokio::test]
async fn refresh_all_isolates_failures_per_source() {
    let harness = Harness::start().await;
    let failing = harness.add_m3u_source("/fail.m3u");
    let working = harness.add_m3u_source("/list.m3u");

    let results = harness
        .service
        .refresh_all_sources()
        .await
        .expect("sources listed");

    let by_id: HashMap<_, _> = results
        .into_iter()
        .map(|entry| (entry.source_id, entry.result))
        .collect();
    assert!(matches!(by_id[&failing.id], Err(IptvError::Network(_))));
    assert_eq!(
        by_id[&working.id].as_ref().expect("working").channel_count,
        2
    );
    assert_eq!(harness.channels(&working.id).len(), 2);
}

#[tokio::test]
async fn startup_refreshes_only_stale_sources() {
    let harness = Harness::start().await;
    let now = now();
    let fresh = harness.add_m3u_source("/a.m3u");
    harness.set_last_sync(&fresh.id, now - Duration::from_secs(2 * 60));
    let stale = harness.add_m3u_source("/b.m3u");
    harness.set_last_sync(&stale.id, now - Duration::from_secs(30 * 60));
    let never_synced = harness.add_m3u_source("/c.m3u");

    harness.service.refresh_stale_sources(now).await;

    assert_eq!(harness.hits.of("/a.m3u"), 0);
    assert_eq!(harness.hits.of("/b.m3u"), 1);
    assert_eq!(harness.hits.of("/c.m3u"), 1);
    assert!(harness.states_for(&fresh.id).is_empty());
    assert_eq!(harness.channels(&stale.id).len(), 2);
    assert_eq!(harness.channels(&never_synced.id).len(), 2);
}

#[tokio::test]
async fn startup_with_no_sources_does_nothing() {
    let harness = Harness::start().await;

    harness.service.refresh_stale_sources(now()).await;

    assert!(harness.events.lock().expect("events lock").is_empty());
}

#[tokio::test]
async fn manual_refresh_ignores_stale_threshold() {
    let harness = Harness::start().await;
    let source = harness.add_m3u_source("/list.m3u");
    harness.set_last_sync(&source.id, now());

    harness
        .service
        .refresh_source(&source.id)
        .await
        .expect("refresh runs anyway");

    assert_eq!(harness.hits.of("/list.m3u"), 1);
}
