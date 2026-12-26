use std::collections::HashSet;

use rusqlite::{params, OptionalExtension, Row};

use crate::db::{now, to_unix_timestamp, Database, DbConnection};

use super::source_repository::Store;
use super::{Channel, ChannelId, IptvError, SourceId};

/// Columns read by `map_channel`, in a form usable in `SELECT` lists.
const CHANNEL_COLUMNS: &str = "id, source_id, external_id, name, logo_url, group_name, stream_url";

pub struct ChannelRepository<'a> {
    store: Store<'a>,
}

impl<'a> ChannelRepository<'a> {
    pub fn new(database: &'a Database) -> Self {
        Self {
            store: Store::Database(database),
        }
    }

    /// Operates on a connection the caller already holds (see `Database::transaction`).
    pub fn with_connection(connection: &'a DbConnection) -> Self {
        Self {
            store: Store::Connection(connection),
        }
    }

    /// Returns the channels of a source in playlist order.
    pub fn list_channels_by_source(&self, source_id: &SourceId) -> Result<Vec<Channel>, IptvError> {
        self.store.with(|connection| {
            let mut statement = connection.prepare(&format!(
                "SELECT {CHANNEL_COLUMNS} FROM channels WHERE source_id = ?1 ORDER BY position"
            ))?;
            let channels = statement
                .query_map([source_id.as_str()], map_channel)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            channels
                .into_iter()
                .map(|channel| reveal_stream_url(connection, channel))
                .collect()
        })
    }

    /// Returns one cached channel, including its stream URL. Never expose the
    /// result to the frontend as is: the URL may embed provider credentials.
    pub fn get_channel(&self, channel_id: &ChannelId) -> Result<Option<Channel>, IptvError> {
        self.store.with(|connection| {
            let channel = connection
                .query_row(
                    &format!("SELECT {CHANNEL_COLUMNS} FROM channels WHERE id = ?1"),
                    [channel_id.as_str()],
                    map_channel,
                )
                .optional()?;
            channel
                .map(|channel| reveal_stream_url(connection, channel))
                .transpose()
        })
    }

    /// Atomically swaps the cached channel set of a source. Channels are matched by
    /// id: changed rows are updated in place, unchanged ones left untouched (so
    /// `updated_at` is the time of the last change), new ones inserted and missing
    /// ones deleted, so a channel that is still offered keeps its row across syncs. A
    /// batch with duplicated ids or channels of another source is rejected before
    /// anything is written. If any write fails the transaction rolls back and the
    /// previous channels remain untouched. When the caller already runs inside a
    /// transaction, that outer transaction is reused.
    pub fn replace_channels_for_source(
        &self,
        source_id: &SourceId,
        channels: &[Channel],
    ) -> Result<(), IptvError> {
        let incoming_ids = validated_ids(source_id, channels)?;
        self.store.with(|connection| {
            let own_transaction = if connection.is_autocommit() {
                log::debug!(
                    "Database transaction started: replacing channels of source {source_id}"
                );
                Some(connection.unchecked_transaction()?)
            } else {
                None
            };

            let stale_ids = {
                let mut select = connection.prepare("SELECT id FROM channels WHERE source_id = ?1")?;
                let existing_ids = select
                    .query_map([source_id.as_str()], |row| row.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                existing_ids
                    .into_iter()
                    .filter(|id| !incoming_ids.contains(id.as_str()))
                    .collect::<Vec<_>>()
            };

            let now = to_unix_timestamp(now());
            let mut upsert = connection.prepare(
                "INSERT INTO channels (id, source_id, external_id, name, logo_url, group_name, stream_url, position, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)
                 ON CONFLICT (id) DO UPDATE SET
                     external_id = excluded.external_id,
                     name = excluded.name,
                     logo_url = excluded.logo_url,
                     group_name = excluded.group_name,
                     stream_url = excluded.stream_url,
                     position = excluded.position,
                     updated_at = excluded.updated_at
                 WHERE channels.external_id IS NOT excluded.external_id
                     OR channels.name IS NOT excluded.name
                     OR channels.logo_url IS NOT excluded.logo_url
                     OR channels.group_name IS NOT excluded.group_name
                     OR channels.stream_url IS NOT excluded.stream_url
                     OR channels.position IS NOT excluded.position",
            )?;
            for (position, channel) in channels.iter().enumerate() {
                upsert.execute(params![
                    channel.id.as_str(),
                    channel.source_id.as_str(),
                    channel.external_id,
                    channel.name,
                    channel.logo_url,
                    channel.group_name,
                    connection.protect("stream_url", channel.id.as_str(), &channel.stream_url)?,
                    position as i64,
                    now,
                ])?;
            }
            drop(upsert);

            let mut delete = connection.prepare("DELETE FROM channels WHERE id = ?1")?;
            for id in &stale_ids {
                delete.execute([id])?;
            }
            drop(delete);

            if let Some(transaction) = own_transaction {
                transaction.commit()?;
            }
            log::info!(
                "Channel replacement completed for source {source_id}: {} channels, {} removed",
                channels.len(),
                stale_ids.len()
            );
            Ok(())
        })
    }

    pub fn delete_channels_by_source(&self, source_id: &SourceId) -> Result<usize, IptvError> {
        let deleted_rows = self.store.with(|connection| {
            Ok(connection.execute(
                "DELETE FROM channels WHERE source_id = ?1",
                [source_id.as_str()],
            )?)
        })?;
        log::info!("Deleted {deleted_rows} channels of source {source_id}");
        Ok(deleted_rows)
    }
}

/// Ids of a channel batch. The upsert would silently merge duplicated ids or
/// update another source's rows, so such a batch is a programming error.
fn validated_ids<'c>(
    source_id: &SourceId,
    channels: &'c [Channel],
) -> Result<HashSet<&'c str>, IptvError> {
    let mut ids = HashSet::with_capacity(channels.len());
    for channel in channels {
        if &channel.source_id != source_id {
            return Err(IptvError::Unknown(format!(
                "channel {} does not belong to source {source_id}",
                channel.id
            )));
        }
        if !ids.insert(channel.id.as_str()) {
            return Err(IptvError::Unknown(format!(
                "duplicated channel id {} for source {source_id}",
                channel.id
            )));
        }
    }
    Ok(ids)
}

fn reveal_stream_url(connection: &DbConnection, channel: Channel) -> Result<Channel, IptvError> {
    let stream_url = connection.reveal("stream_url", channel.id.as_str(), &channel.stream_url)?;
    Ok(Channel {
        stream_url,
        ..channel
    })
}

/// The stream URL is still protected in the result.
fn map_channel(row: &Row<'_>) -> rusqlite::Result<Channel> {
    Ok(Channel {
        id: ChannelId::from(row.get::<_, String>("id")?),
        source_id: SourceId::from(row.get::<_, String>("source_id")?),
        external_id: row.get("external_id")?,
        name: row.get("name")?,
        logo_url: row.get("logo_url")?,
        group_name: row.get("group_name")?,
        stream_url: row.get("stream_url")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::iptv::{SourceConfig, SourceRepository, SourceType};

    fn database_with_source() -> (Database, SourceId) {
        let database = Database::open_in_memory().expect("in-memory database");
        let source = SourceRepository::new(&database)
            .create_source(SourceConfig {
                name: "Playlist".to_string(),
                source_type: SourceType::M3u,
                url: "http://playlist.example/list.m3u".to_string(),
                username: None,
                password: None,
            })
            .expect("create source");
        (database, source.id)
    }

    fn channel(source_id: &SourceId, name: &str) -> Channel {
        Channel {
            id: ChannelId::derive(source_id, name, 0),
            source_id: source_id.clone(),
            external_id: Some(format!("{name}.id")),
            name: name.to_string(),
            logo_url: None,
            group_name: Some("Group".to_string()),
            stream_url: format!("http://stream.example/{name}"),
        }
    }

    fn names(channels: &[Channel]) -> Vec<&str> {
        channels
            .iter()
            .map(|channel| channel.name.as_str())
            .collect()
    }

    #[test]
    fn replace_then_list_preserves_order_and_data() {
        let (database, source_id) = database_with_source();
        let repository = ChannelRepository::new(&database);
        let channels = vec![channel(&source_id, "Zeta"), channel(&source_id, "Alpha")];

        repository
            .replace_channels_for_source(&source_id, &channels)
            .expect("replace");

        let listed = repository
            .list_channels_by_source(&source_id)
            .expect("list");
        assert_eq!(listed, channels);
    }

    #[test]
    fn successful_replacement_leaves_only_new_channels() {
        let (database, source_id) = database_with_source();
        let repository = ChannelRepository::new(&database);
        let old = vec![channel(&source_id, "Old A"), channel(&source_id, "Old B")];
        repository
            .replace_channels_for_source(&source_id, &old)
            .expect("initial replace");

        let new = vec![channel(&source_id, "New A")];
        repository
            .replace_channels_for_source(&source_id, &new)
            .expect("second replace");

        let listed = repository
            .list_channels_by_source(&source_id)
            .expect("list");
        assert_eq!(names(&listed), vec!["New A"]);
    }

    fn renamed(channel: &Channel) -> Channel {
        Channel {
            name: format!("{} renamed", channel.name),
            group_name: Some("Other group".to_string()),
            ..channel.clone()
        }
    }

    fn assert_failed_replacement_keeps(
        database: &Database,
        source_id: &SourceId,
        trigger: &str,
        batch: &[Channel],
        old: &[Channel],
    ) {
        database
            .connection()
            .execute_batch(trigger)
            .expect("create trigger");
        let repository = ChannelRepository::new(database);

        let result = repository.replace_channels_for_source(source_id, batch);

        assert!(matches!(result, Err(IptvError::Database(_))));
        let listed = repository.list_channels_by_source(source_id).expect("list");
        assert_eq!(listed, old);
    }

    #[test]
    fn failed_upsert_rolls_back_updates_and_inserts() {
        let (database, source_id) = database_with_source();
        let old = vec![channel(&source_id, "Old A"), channel(&source_id, "Old B")];
        ChannelRepository::new(&database)
            .replace_channels_for_source(&source_id, &old)
            .expect("initial replace");

        // The update of Old A and the insert of New A both run before Boom fails.
        assert_failed_replacement_keeps(
            &database,
            &source_id,
            "CREATE TEMP TRIGGER fail_on_boom BEFORE INSERT ON channels
             WHEN NEW.name = 'Boom' BEGIN SELECT RAISE(ABORT, 'boom'); END;",
            &[
                renamed(&old[0]),
                channel(&source_id, "New A"),
                channel(&source_id, "Boom"),
            ],
            &old,
        );
    }

    #[test]
    fn failed_stale_delete_rolls_back_the_whole_replacement() {
        let (database, source_id) = database_with_source();
        let old = vec![channel(&source_id, "Old A"), channel(&source_id, "Old B")];
        ChannelRepository::new(&database)
            .replace_channels_for_source(&source_id, &old)
            .expect("initial replace");

        // Old B is no longer offered, so its delete runs last and fails.
        assert_failed_replacement_keeps(
            &database,
            &source_id,
            "CREATE TEMP TRIGGER fail_on_delete BEFORE DELETE ON channels
             BEGIN SELECT RAISE(ABORT, 'delete refused'); END;",
            &[renamed(&old[0]), channel(&source_id, "New A")],
            &old,
        );
    }

    fn assert_batch_rejected(database: &Database, source_id: &SourceId, batch: &[Channel]) {
        let repository = ChannelRepository::new(database);
        repository
            .replace_channels_for_source(source_id, &[channel(source_id, "Old")])
            .expect("seed");

        let result = repository.replace_channels_for_source(source_id, batch);

        assert!(matches!(result, Err(IptvError::Unknown(_))));
        let listed = repository.list_channels_by_source(source_id).expect("list");
        assert_eq!(names(&listed), vec!["Old"]);
    }

    #[test]
    fn batch_with_duplicated_ids_is_rejected_without_writing() {
        let (database, source_id) = database_with_source();
        let duplicated = channel(&source_id, "Dup");
        let batch = vec![
            duplicated.clone(),
            Channel {
                name: "Dup again".to_string(),
                ..duplicated
            },
        ];

        assert_batch_rejected(&database, &source_id, &batch);
    }

    #[test]
    fn batch_with_channels_of_another_source_is_rejected_without_writing() {
        let (database, source_id) = database_with_source();
        let other = SourceId::from("other".to_string());
        let batch = vec![channel(&source_id, "Mine"), channel(&other, "Foreign")];

        assert_batch_rejected(&database, &source_id, &batch);
    }

    /// `(created_at, updated_at)` of a stored channel.
    fn timestamps_of(database: &Database, id: &ChannelId) -> Option<(i64, i64)> {
        database
            .connection()
            .query_row(
                "SELECT created_at, updated_at FROM channels WHERE id = ?1",
                [id.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .expect("query timestamps")
    }

    #[test]
    fn replacement_updates_changed_rows_only_and_removes_missing_ones() {
        let (database, source_id) = database_with_source();
        let repository = ChannelRepository::new(&database);
        let unchanged = channel(&source_id, "Unchanged");
        let kept = channel(&source_id, "Kept");
        let dropped = channel(&source_id, "Dropped");
        repository
            .replace_channels_for_source(
                &source_id,
                &[unchanged.clone(), kept.clone(), dropped.clone()],
            )
            .expect("initial replace");
        database
            .connection()
            .execute("UPDATE channels SET created_at = 1, updated_at = 1", [])
            .expect("backdate rows");

        let renamed = renamed(&kept);
        let added = channel(&source_id, "Added");
        repository
            .replace_channels_for_source(
                &source_id,
                &[unchanged.clone(), renamed.clone(), added.clone()],
            )
            .expect("second replace");

        let listed = repository
            .list_channels_by_source(&source_id)
            .expect("list");
        assert_eq!(listed, vec![unchanged.clone(), renamed, added]);
        assert_eq!(timestamps_of(&database, &unchanged.id), Some((1, 1)));
        let (kept_created_at, kept_updated_at) =
            timestamps_of(&database, &kept.id).expect("kept row");
        assert_eq!(kept_created_at, 1);
        assert!(kept_updated_at > 1);
        assert_eq!(timestamps_of(&database, &dropped.id), None);
    }

    #[test]
    fn get_channel_returns_the_stored_channel_with_its_stream_url() {
        let (database, source_id) = database_with_source();
        let repository = ChannelRepository::new(&database);
        let channels = vec![channel(&source_id, "A"), channel(&source_id, "B")];
        repository
            .replace_channels_for_source(&source_id, &channels)
            .expect("replace");

        let found = repository.get_channel(&channels[1].id).expect("get");

        assert_eq!(found, Some(channels[1].clone()));
    }

    #[test]
    fn get_channel_returns_none_for_unknown_ids() {
        let (database, source_id) = database_with_source();

        let found = ChannelRepository::new(&database)
            .get_channel(&ChannelId::derive(&source_id, "missing", 0))
            .expect("get");

        assert_eq!(found, None);
    }

    #[test]
    fn replacement_does_not_touch_other_sources() {
        let (database, source_id) = database_with_source();
        let other_id = SourceRepository::new(&database)
            .create_source(SourceConfig {
                name: "Other".to_string(),
                source_type: SourceType::M3u,
                url: "http://other.example/list.m3u".to_string(),
                username: None,
                password: None,
            })
            .expect("create other source")
            .id;
        let repository = ChannelRepository::new(&database);
        repository
            .replace_channels_for_source(&other_id, &[channel(&other_id, "Other channel")])
            .expect("replace other");

        repository
            .replace_channels_for_source(&source_id, &[channel(&source_id, "Mine")])
            .expect("replace mine");

        let other = repository
            .list_channels_by_source(&other_id)
            .expect("list other");
        assert_eq!(names(&other), vec!["Other channel"]);
    }

    #[test]
    fn delete_channels_by_source() {
        let (database, source_id) = database_with_source();
        let repository = ChannelRepository::new(&database);
        repository
            .replace_channels_for_source(&source_id, &[channel(&source_id, "A")])
            .expect("replace");

        let deleted = repository
            .delete_channels_by_source(&source_id)
            .expect("delete");

        assert_eq!(deleted, 1);
        assert!(repository
            .list_channels_by_source(&source_id)
            .expect("list")
            .is_empty());
    }

    #[test]
    fn deleting_source_cascades_to_channels() {
        let (database, source_id) = database_with_source();
        let repository = ChannelRepository::new(&database);
        repository
            .replace_channels_for_source(&source_id, &[channel(&source_id, "A")])
            .expect("replace");

        SourceRepository::new(&database)
            .delete_source(&source_id)
            .expect("delete source");

        assert!(repository
            .list_channels_by_source(&source_id)
            .expect("list")
            .is_empty());
    }

    #[test]
    fn outer_transaction_rolls_back_source_and_channels_together() {
        let (database, source_id) = database_with_source();
        let repository = ChannelRepository::new(&database);
        let old = vec![channel(&source_id, "Old")];
        repository
            .replace_channels_for_source(&source_id, &old)
            .expect("seed");

        let result: Result<(), IptvError> = database.transaction(|connection| {
            SourceRepository::with_connection(connection).update_source(
                &source_id,
                SourceConfig {
                    name: "Renamed".to_string(),
                    source_type: SourceType::M3u,
                    url: "http://new.example/list.m3u".to_string(),
                    username: None,
                    password: None,
                },
            )?;
            ChannelRepository::with_connection(connection)
                .replace_channels_for_source(&source_id, &[channel(&source_id, "New")])?;
            Err(IptvError::Unknown("simulated failure".to_string()))
        });

        assert!(matches!(result, Err(IptvError::Unknown(_))));
        let source = SourceRepository::new(&database)
            .get_source(&source_id)
            .expect("get")
            .expect("exists");
        assert_eq!(source.name, "Playlist");
        assert_eq!(
            names(
                &repository
                    .list_channels_by_source(&source_id)
                    .expect("list")
            ),
            vec!["Old"]
        );
    }

    #[test]
    fn channels_require_an_existing_source() {
        let (database, _) = database_with_source();
        let repository = ChannelRepository::new(&database);
        let unknown = SourceId::from("unknown".to_string());

        let result = repository.replace_channels_for_source(&unknown, &[channel(&unknown, "A")]);

        assert!(matches!(result, Err(IptvError::Database(_))));
    }
}
