use rusqlite::Connection;

/// Ordered list of schema migrations. Index `n` corresponds to `user_version` `n + 1`.
const MIGRATIONS: &[&str] = &[include_str!("migrations/001_sources_and_channels.sql")];

pub(super) fn run(connection: &Connection) -> rusqlite::Result<()> {
    let current_version: i64 =
        connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let applied = usize::try_from(current_version).unwrap_or_default();

    for (index, sql) in MIGRATIONS.iter().enumerate().skip(applied) {
        let version = (index + 1) as i64;
        let transaction = connection.unchecked_transaction()?;
        transaction.execute_batch(sql)?;
        transaction.pragma_update(None, "user_version", version)?;
        transaction.commit()?;
        log::info!("Applied database migration {version}");
    }

    Ok(())
}
