use rusqlite::{params, Connection, Row};

use crate::db::{now, to_unix_timestamp, Database};

use super::source_repository::Store;
use super::{Channel, ChannelId, IptvError, SourceId};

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
    pub fn with_connection(connection: &'a Connection) -> Self {
        Self {
            store: Store::Connection(connection),
        }
    }

    /// Returns the channels of a source in playlist order.
    pub fn list_channels_by_source(&self, source_id: &SourceId) -> Result<Vec<Channel>, IptvError> {
        self.store.with(|connection| {
            let mut statement = connection.prepare(
                "SELECT id, source_id, external_id, name, logo_url, group_name, stream_url
                 FROM channels WHERE source_id = ?1 ORDER BY position",
            )?;
            let channels = statement
                .query_map([source_id.as_str()], map_channel)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(channels)
        })
    }

    /// Atomically swaps the cached channel set of a source. If any insert fails the
    /// transaction rolls back and the previous channels remain untouched. When the
    /// caller already runs inside a transaction, that outer transaction is reused.
    pub fn replace_channels_for_source(
        &self,
        source_id: &SourceId,
        channels: &[Channel],
    ) -> Result<(), IptvError> {
        self.store.with(|connection| {
            let own_transaction = if connection.is_autocommit() {
                log::debug!(
                    "Database transaction started: replacing channels of source {source_id}"
                );
                Some(connection.unchecked_transaction()?)
            } else {
                None
            };

            connection.execute(
                "DELETE FROM channels WHERE source_id = ?1",
                [source_id.as_str()],
            )?;

            let now = to_unix_timestamp(now());
            let mut insert = connection.prepare(
                "INSERT INTO channels (id, source_id, external_id, name, logo_url, group_name, stream_url, position, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)",
            )?;
            for (position, channel) in channels.iter().enumerate() {
                insert.execute(params![
                    channel.id.as_str(),
                    channel.source_id.as_str(),
                    channel.external_id,
                    channel.name,
                    channel.logo_url,
                    channel.group_name,
                    channel.stream_url,
                    position as i64,
                    now,
                ])?;
            }
            drop(insert);

            if let Some(transaction) = own_transaction {
                transaction.commit()?;
            }
            log::info!(
                "Channel replacement completed for source {source_id}: {} channels",
                channels.len()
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
            id: ChannelId::generate(),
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

    #[test]
    fn failed_replacement_rolls_back_and_keeps_old_channels() {
        let (database, source_id) = database_with_source();
        let repository = ChannelRepository::new(&database);
        let old = vec![channel(&source_id, "Old A"), channel(&source_id, "Old B")];
        repository
            .replace_channels_for_source(&source_id, &old)
            .expect("initial replace");

        // A duplicated primary key makes the third insert fail mid-transaction.
        let duplicated = channel(&source_id, "Dup");
        let broken = vec![
            channel(&source_id, "New A"),
            duplicated.clone(),
            Channel {
                name: "Dup again".to_string(),
                ..duplicated
            },
        ];
        let result = repository.replace_channels_for_source(&source_id, &broken);

        assert!(matches!(result, Err(IptvError::Database(_))));
        let listed = repository
            .list_channels_by_source(&source_id)
            .expect("list");
        assert_eq!(names(&listed), vec!["Old A", "Old B"]);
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
