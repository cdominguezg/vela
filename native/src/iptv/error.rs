use serde::Serialize;
use thiserror::Error;

use crate::db::VaultError;

/// Errors produced by the IPTV core. Messages never contain credentials or
/// credential-bearing URLs so they can be surfaced to the UI and logs safely.
#[derive(Debug, Error)]
pub enum IptvError {
    #[error("network error: {0}")]
    Network(String),
    #[error("authentication with the provider failed")]
    Authentication,
    #[error("invalid source: {0}")]
    InvalidSource(String),
    #[error("parsing error: {0}")]
    Parsing(String),
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("credential storage error: {0}")]
    CredentialStore(#[from] VaultError),
    #[error("source not found")]
    SourceNotFound,
    #[error("channel not found")]
    ChannelNotFound,
    #[error("source is already refreshing")]
    AlreadyRefreshing,
    #[error("unknown error: {0}")]
    Unknown(String),
}

/// Frontend-safe error category. Serialized in snake_case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IptvErrorKind {
    Network,
    Authentication,
    InvalidSource,
    Parsing,
    Database,
    CredentialStore,
    SourceNotFound,
    ChannelNotFound,
    AlreadyRefreshing,
    Unknown,
}

impl IptvError {
    pub fn kind(&self) -> IptvErrorKind {
        match self {
            Self::Network(_) => IptvErrorKind::Network,
            Self::Authentication => IptvErrorKind::Authentication,
            Self::InvalidSource(_) => IptvErrorKind::InvalidSource,
            Self::Parsing(_) => IptvErrorKind::Parsing,
            Self::Database(_) => IptvErrorKind::Database,
            Self::CredentialStore(_) => IptvErrorKind::CredentialStore,
            Self::SourceNotFound => IptvErrorKind::SourceNotFound,
            Self::ChannelNotFound => IptvErrorKind::ChannelNotFound,
            Self::AlreadyRefreshing => IptvErrorKind::AlreadyRefreshing,
            Self::Unknown(_) => IptvErrorKind::Unknown,
        }
    }
}

impl From<reqwest::Error> for IptvError {
    fn from(error: reqwest::Error) -> Self {
        // Strip the URL: it may carry a username and password in path or query.
        let error = error.without_url();
        if error.is_decode() {
            return Self::Parsing(error.to_string());
        }
        Self::Network(error.to_string())
    }
}
