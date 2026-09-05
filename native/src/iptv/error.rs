use thiserror::Error;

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
    #[error("source not found")]
    SourceNotFound,
    #[error("unknown error: {0}")]
    Unknown(String),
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
