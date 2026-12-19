//! Shared fixture: in-memory database, sync service with recorded events, and a
//! local HTTP server that serves playlists, Xtream endpoints, failures and slow
//! responses while counting requests per path.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use time::OffsetDateTime;
use vela_lib::db::Database;
use vela_lib::iptv::sync::{SourceSyncService, SyncState, SyncStateChanged};
use vela_lib::iptv::{
    Channel, ChannelId, ChannelRepository, Source, SourceConfig, SourceId, SourceRepository,
    SourceType,
};

use super::Response;

pub const PLAYLIST: &str = concat!(
    "#EXTM3U\n",
    "#EXTINF:-1 tvg-id=\"bbc1.uk\" group-title=\"UK\",BBC One\nhttp://provider.example/live/123\n",
    "#EXTINF:-1 group-title=\"UK\",BBC Two\nhttp://provider.example/live/124\n",
);

/// What `/rotating.m3u` serves from its second request on: BBC One renamed with a
/// rotated stream token, BBC Two dropped and BBC Three added.
pub const ROTATED_PLAYLIST: &str = concat!(
    "#EXTM3U\n",
    "#EXTINF:-1 tvg-id=\"bbc1.uk\" group-title=\"UK\",BBC One HD\nhttp://provider.example/live/123?token=rotated\n",
    "#EXTINF:-1 group-title=\"UK\",BBC Three\nhttp://provider.example/live/125\n",
);

const SLOW_RESPONSE: Duration = Duration::from_millis(300);

/// Counts requests per path and serves playlists, failures, or slow responses.
#[derive(Clone, Default)]
pub struct Hits(pub Arc<Mutex<HashMap<String, usize>>>);

impl Hits {
    /// Records a request and returns how many `target` has received, this one included.
    pub fn record(&self, target: &str) -> usize {
        let mut hits = self.0.lock().expect("hits lock");
        let count = hits.entry(target.to_string()).or_default();
        *count += 1;
        *count
    }

    pub fn of(&self, target: &str) -> usize {
        self.0
            .lock()
            .expect("hits lock")
            .get(target)
            .copied()
            .unwrap_or_default()
    }
}

pub const LIVE_CATEGORIES: &str =
    r#"[{"category_id": "1", "category_name": "News", "parent_id": 0}]"#;
pub const LIVE_STREAMS: &str = r#"[
    {"num": 1, "name": "BBC One", "stream_type": "live", "stream_id": 123, "stream_icon": "", "category_id": "1"}
]"#;

/// Xtream passwords the server accepts: the original and a changed one.
pub const ACCEPTED_PASSWORDS: [&str; 2] = ["s3cret", "rotated"];

/// Answers `target`; `hit` counts the requests to it so far, this one included.
pub fn route(target: &str, hit: usize) -> Response {
    if target.starts_with("/player_api.php?") {
        if !ACCEPTED_PASSWORDS
            .iter()
            .any(|password| target.contains(&format!("password={password}&")))
        {
            return Response::status(401);
        }
        if target.ends_with("action=get_live_categories") {
            return Response::ok(LIVE_CATEGORIES);
        }
        return Response::ok(LIVE_STREAMS);
    }
    match target {
        "/fail.m3u" => Response::status(500),
        "/slow.m3u" | "/slow-b.m3u" => Response::ok(PLAYLIST).with_delay(SLOW_RESPONSE),
        "/rotating.m3u" if hit > 1 => Response::ok(ROTATED_PLAYLIST),
        _ => Response::ok(PLAYLIST),
    }
}

pub struct Harness {
    pub database: Arc<Database>,
    pub service: Arc<SourceSyncService>,
    pub events: Arc<Mutex<Vec<SyncStateChanged>>>,
    pub hits: Hits,
    pub base_url: String,
}

impl Harness {
    pub async fn start() -> Self {
        let hits = Hits::default();
        let server = {
            let hits = hits.clone();
            super::start(move |target| {
                let hit = hits.record(target);
                route(target, hit)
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

    pub fn add_m3u_source(&self, path: &str) -> Source {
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

    pub fn set_last_sync(&self, source_id: &SourceId, at: OffsetDateTime) {
        SourceRepository::new(&self.database)
            .update_last_sync(source_id, at)
            .expect("update last sync");
    }

    pub fn seed_channels(&self, source_id: &SourceId, names: &[&str]) -> Vec<Channel> {
        let channels = names
            .iter()
            .map(|name| {
                let stream_url = format!("http://old.example/{name}");
                Channel {
                    // Deterministic id. Served playlists never contain these URLs,
                    // so a refresh always replaces seeded rows.
                    id: ChannelId::derive(source_id, &format!("url:{stream_url}"), 0),
                    source_id: source_id.clone(),
                    external_id: None,
                    name: name.to_string(),
                    logo_url: None,
                    group_name: None,
                    stream_url,
                }
            })
            .collect::<Vec<_>>();
        ChannelRepository::new(&self.database)
            .replace_channels_for_source(source_id, &channels)
            .expect("seed channels");
        channels
    }

    pub fn source(&self, source_id: &SourceId) -> Source {
        SourceRepository::new(&self.database)
            .get_source(source_id)
            .expect("get source")
            .expect("source exists")
    }

    pub fn channels(&self, source_id: &SourceId) -> Vec<Channel> {
        ChannelRepository::new(&self.database)
            .list_channels_by_source(source_id)
            .expect("list channels")
    }

    pub fn states_for(&self, source_id: &SourceId) -> Vec<SyncState> {
        self.events
            .lock()
            .expect("events lock")
            .iter()
            .filter(|change| &change.source_id == source_id)
            .map(|change| change.state.clone())
            .collect()
    }

    pub async fn wait_until_refreshing(&self, source_id: &SourceId) {
        for _ in 0..400 {
            if self.service.state_of(source_id).is_refreshing() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("source {source_id} never entered Refreshing");
    }
}

pub fn now() -> OffsetDateTime {
    OffsetDateTime::now_utc()
        .replace_nanosecond(0)
        .expect("whole seconds")
}
