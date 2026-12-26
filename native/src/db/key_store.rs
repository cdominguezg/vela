use std::sync::Mutex;

use super::vault::VaultError;

/// Where the key that protects stored credentials lives, outside the database.
pub trait KeyStore: Send + Sync {
    /// The key, or `None` when none was ever saved.
    fn load(&self) -> Result<Option<Vec<u8>>, VaultError>;
    fn save(&self, key: &[u8]) -> Result<(), VaultError>;
}

/// Credential storage of the operating system: the keychain on macOS and the
/// Credential Manager on Windows.
#[cfg(any(target_os = "macos", windows))]
pub struct SystemKeyStore {
    service: String,
}

#[cfg(any(target_os = "macos", windows))]
impl SystemKeyStore {
    const ACCOUNT: &'static str = "database-key";

    /// `service` names the application in the system's credential list.
    pub fn new(service: &str) -> Self {
        Self {
            service: service.to_string(),
        }
    }

    fn entry(&self) -> Result<keyring::Entry, VaultError> {
        keyring::Entry::new(&self.service, Self::ACCOUNT).map_err(unavailable)
    }
}

#[cfg(any(target_os = "macos", windows))]
impl KeyStore for SystemKeyStore {
    fn load(&self) -> Result<Option<Vec<u8>>, VaultError> {
        match self.entry()?.get_secret() {
            Ok(key) => Ok(Some(key)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(unavailable(error)),
        }
    }

    fn save(&self, key: &[u8]) -> Result<(), VaultError> {
        self.entry()?.set_secret(key).map_err(unavailable)
    }
}

#[cfg(any(target_os = "macos", windows))]
fn unavailable(error: keyring::Error) -> VaultError {
    VaultError::Unavailable(error.to_string())
}

/// Platforms without an integrated credential storage yet. Failing is better than
/// silently storing credentials unprotected.
#[cfg(not(any(target_os = "macos", windows)))]
pub struct SystemKeyStore;

#[cfg(not(any(target_os = "macos", windows)))]
impl SystemKeyStore {
    pub fn new(_service: &str) -> Self {
        Self
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
impl KeyStore for SystemKeyStore {
    fn load(&self) -> Result<Option<Vec<u8>>, VaultError> {
        Err(VaultError::Unavailable(
            "not supported on this platform yet".to_string(),
        ))
    }

    fn save(&self, _key: &[u8]) -> Result<(), VaultError> {
        self.load().map(|_| ())
    }
}

/// Keeps the key in memory, for databases that do not outlive the process.
#[derive(Default)]
pub struct MemoryKeyStore {
    key: Mutex<Option<Vec<u8>>>,
}

impl KeyStore for MemoryKeyStore {
    fn load(&self) -> Result<Option<Vec<u8>>, VaultError> {
        Ok(self
            .key
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone())
    }

    fn save(&self, key: &[u8]) -> Result<(), VaultError> {
        *self
            .key
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(key.to_vec());
        Ok(())
    }
}
