use std::sync::Arc;

use crate::db::Database;

mod channel_repository;
mod error;
pub mod m3u;
mod model;
mod provider;
mod source_repository;
pub mod sync;
pub mod xtream;

pub use channel_repository::ChannelRepository;
pub use error::{IptvError, IptvErrorKind};
pub use model::{
    Channel, ChannelId, ChannelIdAllocator, Source, SourceConfig, SourceId, SourceType,
    UNTITLED_CHANNEL_NAME,
};
pub use provider::IptvSource;
pub use source_repository::SourceRepository;

/// Runs synchronous SQLite work on the blocking thread pool so the async runtime
/// is never stalled by large channel imports.
pub async fn with_database<T, F>(database: &Arc<Database>, task: F) -> Result<T, IptvError>
where
    T: Send + 'static,
    F: FnOnce(&Database) -> Result<T, IptvError> + Send + 'static,
{
    let database = Arc::clone(database);
    tokio::task::spawn_blocking(move || task(&database))
        .await
        .map_err(|error| IptvError::Unknown(format!("database task failed: {error}")))?
}
