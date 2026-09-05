//! Source lifecycle operations that must validate a configuration against the
//! provider before it is persisted: add, edit and delete.

use crate::db;
use crate::iptv::{
    with_database, Channel, ChannelRepository, IptvError, Source, SourceConfig, SourceId,
    SourceRepository,
};

use super::provider::Provider;
use super::{SourceSyncService, SyncState};

impl SourceSyncService {
    /// Validates a new configuration by fetching its channels, then persists the
    /// source together with its first channel cache in one transaction. Nothing is
    /// stored when the provider rejects the configuration.
    pub async fn add_source(&self, config: SourceConfig) -> Result<Source, IptvError> {
        validate_config(&config)?;
        log::info!("Validating new {} source", config.source_type.as_str());

        let provisional_id = SourceId::generate();
        let provider = Provider::for_config(provisional_id, &config, self.client.clone())?;
        let channels = provider.fetch_channels().await?;
        let channel_count = channels.len();

        let source = with_database(&self.database, move |database| {
            database.transaction(|connection| {
                let sources = SourceRepository::with_connection(connection);
                let source = sources.create_source(config)?;
                let channels = reassign_source(channels, &source.id);
                ChannelRepository::with_connection(connection)
                    .replace_channels_for_source(&source.id, &channels)?;
                let synced_at = db::now();
                sources.update_last_sync(&source.id, synced_at)?;
                Ok(Source {
                    last_sync_at: Some(synced_at),
                    ..source
                })
            })
        })
        .await?;

        log::info!("Added source {} with {channel_count} channels", source.id);
        self.set_state(
            &source.id,
            SyncState::Success {
                channel_count,
                last_sync_at: source.last_sync_at.unwrap_or_else(db::now),
            },
        );
        Ok(source)
    }

    /// Updates a source. When connection details change the new configuration is
    /// validated by fetching before anything is overwritten, and configuration,
    /// channel cache and sync time are then written in one transaction; a failure
    /// leaves the stored configuration and cache untouched. A name-only change skips
    /// the provider entirely. An empty password keeps the current one.
    pub async fn update_source(
        &self,
        source_id: &SourceId,
        changes: SourceConfig,
    ) -> Result<Source, IptvError> {
        let existing = {
            let source_id = source_id.clone();
            with_database(&self.database, move |database| {
                SourceRepository::new(database).get_source(&source_id)
            })
            .await?
            .ok_or(IptvError::SourceNotFound)?
        };

        let config = SourceConfig {
            password: changes.password.or_else(|| existing.password.clone()),
            ..changes
        };
        validate_config(&config)?;

        let connection_changed = config.source_type != existing.source_type
            || config.url != existing.url
            || config.username != existing.username
            || config.password != existing.password;

        if !connection_changed {
            let id = source_id.clone();
            let updated = with_database(&self.database, move |database| {
                SourceRepository::new(database).update_source(&id, config)
            })
            .await?;
            log::info!("Renamed source {source_id}");
            return Ok(updated);
        }

        let previous_state = self.state_of(source_id);
        let guard = self.begin_refresh(source_id)?;
        log::info!("Validating updated configuration of source {source_id}");

        let result = self
            .apply_connection_change(source_id.clone(), config)
            .await;
        match &result {
            Ok((source, channel_count)) => {
                log::info!("Updated source {source_id}, {channel_count} channels");
                guard.finish(SyncState::Success {
                    channel_count: *channel_count,
                    last_sync_at: source.last_sync_at.unwrap_or_else(db::now),
                });
            }
            Err(error) => {
                log::warn!(
                    "Rejected configuration change of source {source_id}: {:?}",
                    error.kind()
                );
                guard.finish(previous_state);
            }
        }
        result.map(|(source, _)| source)
    }

    /// Deletes a source and its cached channels. Refused while a refresh is running.
    pub async fn delete_source(&self, source_id: &SourceId) -> Result<(), IptvError> {
        if self.state_of(source_id).is_refreshing() {
            return Err(IptvError::AlreadyRefreshing);
        }

        let id = source_id.clone();
        with_database(&self.database, move |database| {
            SourceRepository::new(database).delete_source(&id)
        })
        .await?;

        self.lock_states().remove(source_id);
        log::info!("Deleted source {source_id}");
        Ok(())
    }

    async fn apply_connection_change(
        &self,
        source_id: SourceId,
        config: SourceConfig,
    ) -> Result<(Source, usize), IptvError> {
        let provider = Provider::for_config(source_id.clone(), &config, self.client.clone())?;
        let channels = provider.fetch_channels().await?;
        let channel_count = channels.len();

        let source = with_database(&self.database, move |database| {
            database.transaction(|connection| {
                let sources = SourceRepository::with_connection(connection);
                let updated = sources.update_source(&source_id, config)?;
                ChannelRepository::with_connection(connection)
                    .replace_channels_for_source(&source_id, &channels)?;
                let synced_at = db::now();
                sources.update_last_sync(&source_id, synced_at)?;
                Ok(Source {
                    last_sync_at: Some(synced_at),
                    ..updated
                })
            })
        })
        .await?;

        Ok((source, channel_count))
    }
}

fn validate_config(config: &SourceConfig) -> Result<(), IptvError> {
    if config.name.trim().is_empty() {
        return Err(IptvError::InvalidSource("name is required".to_string()));
    }
    if config.url.trim().is_empty() {
        return Err(IptvError::InvalidSource("URL is required".to_string()));
    }
    if config.source_type == crate::iptv::SourceType::Xtream {
        if config
            .username
            .as_deref()
            .is_none_or(|value| value.trim().is_empty())
        {
            return Err(IptvError::InvalidSource("username is required".to_string()));
        }
        if config.password.as_deref().is_none_or(str::is_empty) {
            return Err(IptvError::InvalidSource("password is required".to_string()));
        }
    }
    Ok(())
}

fn reassign_source(channels: Vec<Channel>, source_id: &SourceId) -> Vec<Channel> {
    channels
        .into_iter()
        .map(|channel| Channel {
            source_id: source_id.clone(),
            ..channel
        })
        .collect()
}
