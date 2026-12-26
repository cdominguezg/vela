use rusqlite::{params, OptionalExtension, Row};
use time::OffsetDateTime;

use crate::db::{from_unix_timestamp, now, to_unix_timestamp, Database, DbConnection};

use super::{IptvError, Source, SourceConfig, SourceId, SourceType};

const SOURCE_COLUMNS: &str =
    "id, name, source_type, url, username, password, created_at, updated_at, last_sync_at";

pub struct SourceRepository<'a> {
    store: Store<'a>,
}

/// Either locks the shared database per call or reuses a connection that the
/// caller already holds, typically inside `Database::transaction`.
pub(super) enum Store<'a> {
    Database(&'a Database),
    Connection(&'a DbConnection),
}

impl Store<'_> {
    pub(super) fn with<T>(
        &self,
        work: impl FnOnce(&DbConnection) -> Result<T, IptvError>,
    ) -> Result<T, IptvError> {
        match self {
            Self::Database(database) => work(&database.connection()),
            Self::Connection(connection) => work(connection),
        }
    }
}

impl<'a> SourceRepository<'a> {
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

    pub fn create_source(&self, config: SourceConfig) -> Result<Source, IptvError> {
        self.create_source_with_id(SourceId::generate(), config)
    }

    /// Creates a source under an id reserved beforehand, such as the one its first
    /// channels were fetched with, so their derived ids remain valid once stored.
    pub(crate) fn create_source_with_id(
        &self,
        id: SourceId,
        config: SourceConfig,
    ) -> Result<Source, IptvError> {
        let now = now();
        let source = Source {
            id,
            name: config.name,
            source_type: config.source_type,
            url: config.url,
            username: config.username,
            password: config.password,
            created_at: now,
            updated_at: now,
            last_sync_at: None,
        };

        self.store.with(|connection| {
            let stored = StoredCredentials::protect(connection, &source)?;
            connection.execute(
                "INSERT INTO sources (id, name, source_type, url, username, password, created_at, updated_at, last_sync_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL)",
                params![
                    source.id.as_str(),
                    source.name,
                    source.source_type.as_str(),
                    stored.url,
                    stored.username,
                    stored.password,
                    to_unix_timestamp(source.created_at),
                    to_unix_timestamp(source.updated_at),
                ],
            )?;
            Ok(())
        })?;

        log::info!(
            "Created {} source {} ({})",
            source.source_type.as_str(),
            source.id,
            source.name
        );
        Ok(source)
    }

    pub fn get_source(&self, id: &SourceId) -> Result<Option<Source>, IptvError> {
        self.store.with(|connection| {
            connection
                .query_row(
                    &format!("SELECT {SOURCE_COLUMNS} FROM sources WHERE id = ?1"),
                    [id.as_str()],
                    map_source,
                )
                .optional()?
                .map(|source| reveal_credentials(connection, source))
                .transpose()
        })
    }

    pub fn list_sources(&self) -> Result<Vec<Source>, IptvError> {
        self.store.with(|connection| {
            let mut statement = connection.prepare(&format!(
                "SELECT {SOURCE_COLUMNS} FROM sources ORDER BY created_at, name"
            ))?;
            let sources = statement
                .query_map([], map_source)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            sources
                .into_iter()
                .map(|source| reveal_credentials(connection, source))
                .collect()
        })
    }

    pub fn update_source(&self, id: &SourceId, config: SourceConfig) -> Result<Source, IptvError> {
        let existing = self.get_source(id)?.ok_or(IptvError::SourceNotFound)?;
        let updated = Source {
            id: existing.id,
            name: config.name,
            source_type: config.source_type,
            url: config.url,
            username: config.username,
            password: config.password,
            created_at: existing.created_at,
            updated_at: now(),
            last_sync_at: existing.last_sync_at,
        };

        let updated_rows = self.store.with(|connection| {
            let stored = StoredCredentials::protect(connection, &updated)?;
            Ok(connection.execute(
                "UPDATE sources
                 SET name = ?2, source_type = ?3, url = ?4, username = ?5, password = ?6, updated_at = ?7
                 WHERE id = ?1",
                params![
                    id.as_str(),
                    updated.name,
                    updated.source_type.as_str(),
                    stored.url,
                    stored.username,
                    stored.password,
                    to_unix_timestamp(updated.updated_at),
                ],
            )?)
        })?;
        if updated_rows == 0 {
            return Err(IptvError::SourceNotFound);
        }

        log::info!("Updated source {id}");
        Ok(updated)
    }

    /// Deletes the source. Its channels are removed by the `ON DELETE CASCADE` constraint.
    pub fn delete_source(&self, id: &SourceId) -> Result<(), IptvError> {
        let deleted_rows = self.store.with(|connection| {
            Ok(connection.execute("DELETE FROM sources WHERE id = ?1", [id.as_str()])?)
        })?;
        if deleted_rows == 0 {
            return Err(IptvError::SourceNotFound);
        }

        log::info!("Deleted source {id}");
        Ok(())
    }

    pub fn update_last_sync(
        &self,
        id: &SourceId,
        synced_at: OffsetDateTime,
    ) -> Result<(), IptvError> {
        let updated_rows = self.store.with(|connection| {
            Ok(connection.execute(
                "UPDATE sources SET last_sync_at = ?2 WHERE id = ?1",
                params![id.as_str(), to_unix_timestamp(synced_at)],
            )?)
        })?;
        if updated_rows == 0 {
            return Err(IptvError::SourceNotFound);
        }
        Ok(())
    }
}

/// Connection details as they are written to the database. The URL counts too:
/// playlist addresses often carry the account in them.
struct StoredCredentials {
    url: String,
    username: Option<String>,
    password: Option<String>,
}

impl StoredCredentials {
    fn protect(connection: &DbConnection, source: &Source) -> Result<Self, IptvError> {
        let protect = |column, value: &str| connection.protect(column, source.id.as_str(), value);
        Ok(Self {
            url: protect("url", &source.url)?,
            username: source
                .username
                .as_deref()
                .map(|username| protect("username", username))
                .transpose()?,
            password: source
                .password
                .as_deref()
                .map(|password| protect("password", password))
                .transpose()?,
        })
    }
}

fn reveal_credentials(connection: &DbConnection, source: Source) -> Result<Source, IptvError> {
    let reveal = |column, stored: &str| connection.reveal(column, source.id.as_str(), stored);
    let url = reveal("url", &source.url)?;
    let username = source
        .username
        .as_deref()
        .map(|username| reveal("username", username))
        .transpose()?;
    let password = source
        .password
        .as_deref()
        .map(|password| reveal("password", password))
        .transpose()?;
    Ok(Source {
        url,
        username,
        password,
        ..source
    })
}

/// Credentials are still protected in the result.
fn map_source(row: &Row<'_>) -> rusqlite::Result<Source> {
    let source_type: String = row.get("source_type")?;
    let source_type = SourceType::parse(&source_type).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            2,
            rusqlite::types::Type::Text,
            format!("unknown source type '{source_type}'").into(),
        )
    })?;
    let last_sync_at: Option<i64> = row.get("last_sync_at")?;

    Ok(Source {
        id: SourceId::from(row.get::<_, String>("id")?),
        name: row.get("name")?,
        source_type,
        url: row.get("url")?,
        username: row.get("username")?,
        password: row.get("password")?,
        created_at: from_unix_timestamp(row.get("created_at")?)?,
        updated_at: from_unix_timestamp(row.get("updated_at")?)?,
        last_sync_at: last_sync_at.map(from_unix_timestamp).transpose()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(name: &str) -> SourceConfig {
        SourceConfig {
            name: name.to_string(),
            source_type: SourceType::Xtream,
            url: "http://xtream.example".to_string(),
            username: Some("alice".to_string()),
            password: Some("s3cret".to_string()),
        }
    }

    fn database() -> Database {
        Database::open_in_memory().expect("in-memory database")
    }

    #[test]
    fn create_then_get() {
        let database = database();
        let repository = SourceRepository::new(&database);

        let created = repository.create_source(config("Home")).expect("create");
        let fetched = repository.get_source(&created.id).expect("get");

        assert_eq!(fetched, Some(created.clone()));
        assert_eq!(created.source_type, SourceType::Xtream);
        assert_eq!(created.username.as_deref(), Some("alice"));
        assert_eq!(created.last_sync_at, None);
    }

    #[test]
    fn get_unknown_returns_none() {
        let database = database();
        let repository = SourceRepository::new(&database);

        let missing = repository
            .get_source(&SourceId::from("missing".to_string()))
            .expect("get");

        assert_eq!(missing, None);
    }

    #[test]
    fn create_then_list() {
        let database = database();
        let repository = SourceRepository::new(&database);

        let first = repository.create_source(config("A")).expect("create");
        let second = repository
            .create_source(SourceConfig {
                source_type: SourceType::M3u,
                username: None,
                password: None,
                ..config("B")
            })
            .expect("create");

        let listed = repository.list_sources().expect("list");
        assert_eq!(listed, vec![first, second]);
    }

    #[test]
    fn create_then_update() {
        let database = database();
        let repository = SourceRepository::new(&database);
        let created = repository.create_source(config("Old")).expect("create");

        let updated = repository
            .update_source(
                &created.id,
                SourceConfig {
                    name: "New".to_string(),
                    source_type: SourceType::M3u,
                    url: "http://playlist.example/list.m3u".to_string(),
                    username: None,
                    password: None,
                },
            )
            .expect("update");

        assert_eq!(updated.name, "New");
        assert_eq!(updated.source_type, SourceType::M3u);
        assert_eq!(updated.password, None);
        assert_eq!(updated.created_at, created.created_at);
        assert_eq!(
            repository.get_source(&created.id).expect("get"),
            Some(updated)
        );
    }

    #[test]
    fn update_unknown_source_fails() {
        let database = database();
        let repository = SourceRepository::new(&database);

        let result = repository.update_source(&SourceId::from("missing".to_string()), config("X"));

        assert!(matches!(result, Err(IptvError::SourceNotFound)));
    }

    #[test]
    fn create_then_delete() {
        let database = database();
        let repository = SourceRepository::new(&database);
        let created = repository.create_source(config("Temp")).expect("create");

        repository.delete_source(&created.id).expect("delete");

        assert_eq!(repository.get_source(&created.id).expect("get"), None);
        assert!(matches!(
            repository.delete_source(&created.id),
            Err(IptvError::SourceNotFound)
        ));
    }

    #[test]
    fn update_last_sync() {
        let database = database();
        let repository = SourceRepository::new(&database);
        let created = repository.create_source(config("Synced")).expect("create");
        let synced_at = OffsetDateTime::from_unix_timestamp(1_700_000_000).expect("timestamp");

        repository
            .update_last_sync(&created.id, synced_at)
            .expect("update last sync");

        let fetched = repository
            .get_source(&created.id)
            .expect("get")
            .expect("exists");
        assert_eq!(fetched.last_sync_at, Some(synced_at));
    }

    #[test]
    fn debug_output_redacts_password() {
        let database = database();
        let repository = SourceRepository::new(&database);
        let created = repository.create_source(config("Secret")).expect("create");

        let debug = format!("{created:?}");

        assert!(debug.contains("[redacted]"));
        assert!(!debug.contains("s3cret"));
    }
}
