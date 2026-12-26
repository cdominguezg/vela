mod key_store;
mod migrations;
mod vault;

use std::ops::Deref;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use rusqlite::Connection;
use time::OffsetDateTime;

use vault::Vault;

pub use key_store::{KeyStore, MemoryKeyStore, SystemKeyStore};
pub use vault::VaultError;

/// Columns that hold or may embed provider credentials.
const PROTECTED_COLUMNS: [(&str, &str); 4] = [
    ("sources", "url"),
    ("sources", "username"),
    ("sources", "password"),
    ("channels", "stream_url"),
];

/// SQLite connection that protects credentials with a key kept outside the file.
pub struct DbConnection {
    connection: Connection,
    vault: Vault,
}

impl Deref for DbConnection {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.connection
    }
}

impl DbConnection {
    /// Encrypts the value of a protected column before storing it.
    pub(crate) fn protect(
        &self,
        column: &str,
        row_id: &str,
        value: &str,
    ) -> Result<String, VaultError> {
        self.vault.protect(&field(column, row_id), value, || {
            !self.has_protected_values()
        })
    }

    /// Reads a stored value of a protected column.
    pub(crate) fn reveal(
        &self,
        column: &str,
        row_id: &str,
        stored: &str,
    ) -> Result<String, VaultError> {
        self.vault.reveal(&field(column, row_id), stored)
    }

    /// Assumes there are some when it cannot tell, which never loses data.
    fn has_protected_values(&self) -> bool {
        PROTECTED_COLUMNS.iter().any(|(table, column)| {
            self.connection
                .query_row(
                    &format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE {column} LIKE ?1)"),
                    [format!("{}%", vault::PREFIX)],
                    |row| row.get(0),
                )
                .unwrap_or(true)
        })
    }
}

fn field(column: &str, row_id: &str) -> String {
    format!("{column}:{row_id}")
}

/// Owns the connection and guarantees the schema is migrated before use.
pub struct Database {
    connection: Mutex<DbConnection>,
}

impl Database {
    pub fn open(path: &Path, key_store: impl KeyStore + 'static) -> rusqlite::Result<Self> {
        Self::initialize(Connection::open(path)?, key_store)
    }

    pub fn open_in_memory() -> rusqlite::Result<Self> {
        Self::initialize(Connection::open_in_memory()?, MemoryKeyStore::default())
    }

    fn initialize(
        connection: Connection,
        key_store: impl KeyStore + 'static,
    ) -> rusqlite::Result<Self> {
        connection.pragma_update(None, "foreign_keys", true)?;
        migrations::run(&connection)?;
        Ok(Self {
            connection: Mutex::new(DbConnection {
                connection,
                vault: Vault::new(Box::new(key_store)),
            }),
        })
    }

    pub(crate) fn connection(&self) -> MutexGuard<'_, DbConnection> {
        self.connection
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Runs `work` inside a single transaction. Any error rolls everything back.
    pub fn transaction<T, E, F>(&self, work: F) -> Result<T, E>
    where
        E: From<rusqlite::Error>,
        F: FnOnce(&DbConnection) -> Result<T, E>,
    {
        let connection = self.connection();
        let transaction = connection.unchecked_transaction()?;
        let value = work(&connection)?;
        transaction.commit()?;
        Ok(value)
    }

    /// Encrypts credentials that older versions stored as they are, and removes
    /// their traces from the file. Does nothing once done.
    pub fn protect_stored_credentials<E>(&self) -> Result<(), E>
    where
        E: From<rusqlite::Error> + From<VaultError>,
    {
        let count = self.transaction(|connection| {
            let mut count = 0;
            for (table, column) in PROTECTED_COLUMNS {
                let mut select = connection.prepare(&format!(
                    "SELECT id, {column} FROM {table}
                     WHERE {column} IS NOT NULL AND {column} NOT LIKE ?1"
                ))?;
                let rows = select
                    .query_map([format!("{}%", vault::PREFIX)], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                let mut update = connection
                    .prepare(&format!("UPDATE {table} SET {column} = ?2 WHERE id = ?1"))?;
                for (id, value) in &rows {
                    let protected = connection.protect(column, id, value)?;
                    // The original is only replaced by something that can be read back.
                    if connection.reveal(column, id, &protected)? != *value {
                        return Err(VaultError::Unreadable.into());
                    }
                    update.execute([id, &protected])?;
                }
                count += rows.len();
            }
            Ok::<_, E>(count)
        })?;
        if count > 0 {
            // Replaced values stay in free pages until the file is rebuilt.
            self.connection().execute_batch("VACUUM")?;
            log::info!("Protected {count} stored credentials");
        }
        Ok(())
    }
}

/// Current time truncated to whole seconds, the precision persisted in SQLite.
pub(crate) fn now() -> OffsetDateTime {
    let now = OffsetDateTime::now_utc();
    now.replace_nanosecond(0).unwrap_or(now)
}

pub(crate) fn to_unix_timestamp(value: OffsetDateTime) -> i64 {
    value.unix_timestamp()
}

pub(crate) fn from_unix_timestamp(value: i64) -> rusqlite::Result<OffsetDateTime> {
    OffsetDateTime::from_unix_timestamp(value).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Integer,
            Box::new(error),
        )
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::iptv::{ChannelRepository, IptvError, SourceId, SourceRepository};

    /// One store shared by successive openings of a database.
    #[derive(Clone, Default)]
    struct SharedKeyStore(Arc<MemoryKeyStore>);

    impl KeyStore for SharedKeyStore {
        fn load(&self) -> Result<Option<Vec<u8>>, VaultError> {
            self.0.load()
        }

        fn save(&self, key: &[u8]) -> Result<(), VaultError> {
            self.0.save(key)
        }
    }

    struct LockedKeyStore;

    impl KeyStore for LockedKeyStore {
        fn load(&self) -> Result<Option<Vec<u8>>, VaultError> {
            Err(VaultError::Unavailable("denied".to_string()))
        }

        fn save(&self, _key: &[u8]) -> Result<(), VaultError> {
            Err(VaultError::Unavailable("denied".to_string()))
        }
    }

    struct TemporaryFile(std::path::PathBuf);

    impl TemporaryFile {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!("vela-{}.sqlite", uuid::Uuid::new_v4())))
        }

        fn contains(&self, text: &str) -> bool {
            let bytes = std::fs::read(&self.0).expect("read database file");
            bytes
                .windows(text.len())
                .any(|window| window == text.as_bytes())
        }
    }

    impl Drop for TemporaryFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    /// Rows as older versions stored them.
    fn insert_unprotected_rows(database: &Database) {
        database
            .connection()
            .execute_batch(
                "INSERT INTO sources VALUES
                     ('s1', 'Home', 'xtream', 'http://host.example', 'alice', 's3cret', 1, 1, NULL);
                 INSERT INTO channels VALUES
                     ('c1', 's1', '1', 'One', NULL, NULL, 'http://host.example/alice/s3cret/1.ts', 0, 1, 1);",
            )
            .expect("insert rows");
    }

    #[test]
    fn stored_credentials_are_protected_without_leaving_traces() {
        let file = TemporaryFile::new();
        let keys = SharedKeyStore::default();
        let database = Database::open(&file.0, keys.clone()).expect("open");
        insert_unprotected_rows(&database);
        assert!(file.contains("s3cret"));

        database
            .protect_stored_credentials::<IptvError>()
            .expect("protect");
        assert!(!file.contains("s3cret"));
        assert!(!file.contains("alice"));
        drop(database);

        let reopened = Database::open(&file.0, keys).expect("reopen");
        reopened
            .protect_stored_credentials::<IptvError>()
            .expect("nothing left to do");
        let source_id = SourceId::from("s1".to_string());
        let source = SourceRepository::new(&reopened)
            .get_source(&source_id)
            .expect("get")
            .expect("source");
        assert_eq!(source.url, "http://host.example");
        assert_eq!(source.username.as_deref(), Some("alice"));
        assert_eq!(source.password.as_deref(), Some("s3cret"));
        let channels = ChannelRepository::new(&reopened)
            .list_channels_by_source(&source_id)
            .expect("list");
        assert_eq!(
            channels[0].stream_url,
            "http://host.example/alice/s3cret/1.ts"
        );
    }

    #[test]
    fn credentials_stay_untouched_and_usable_while_the_key_store_is_locked() {
        let file = TemporaryFile::new();
        let database = Database::open(&file.0, LockedKeyStore).expect("open");
        insert_unprotected_rows(&database);

        let result = database.protect_stored_credentials::<IptvError>();

        assert!(matches!(result, Err(IptvError::CredentialStore(_))));
        let source = SourceRepository::new(&database)
            .get_source(&SourceId::from("s1".to_string()))
            .expect("get")
            .expect("source");
        assert_eq!(source.password.as_deref(), Some("s3cret"));
    }

    #[test]
    fn protected_sources_are_never_overwritten_with_another_key() {
        let file = TemporaryFile::new();
        let database = Database::open(&file.0, MemoryKeyStore::default()).expect("open");
        insert_unprotected_rows(&database);
        database
            .protect_stored_credentials::<IptvError>()
            .expect("protect");
        drop(database);

        let without_key = Database::open(&file.0, MemoryKeyStore::default()).expect("reopen");

        assert!(matches!(
            without_key
                .connection()
                .protect("url", "s2", "http://new.example"),
            Err(VaultError::KeyMissing)
        ));
        assert!(matches!(
            SourceRepository::new(&without_key).list_sources(),
            Err(IptvError::CredentialStore(VaultError::KeyMissing))
        ));
    }
}
