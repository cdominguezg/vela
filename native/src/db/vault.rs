use std::cell::OnceCell;

use aes_gcm_siv::aead::{Aead, KeyInit, OsRng, Payload};
use aes_gcm_siv::{Aes256GcmSiv, Nonce};
use base64::engine::general_purpose::STANDARD_NO_PAD;
use base64::Engine;
use thiserror::Error;

use super::key_store::KeyStore;

/// Marks protected values. Values without it were stored by older versions.
pub(super) const PREFIX: &str = "vela1:";

/// AES-GCM-SIV stays secure when a nonce is reused: it only reveals that two values
/// of the same field are equal. That is what a fixed one is for, as syncs compare
/// stored values to leave unchanged channels alone.
const NONCE: [u8; 12] = [0; 12];

/// Messages never contain the values involved.
#[derive(Debug, Error)]
pub enum VaultError {
    #[error("the system credential storage is not available: {0}")]
    Unavailable(String),
    #[error("the key that protects the saved sources is missing")]
    KeyMissing,
    #[error("a protected value cannot be read")]
    Unreadable,
}

/// Encrypts credentials before they reach the database. The key is read on first
/// use, because the system may ask the user for permission.
pub(super) struct Vault {
    store: Box<dyn KeyStore>,
    cipher: OnceCell<Aes256GcmSiv>,
}

impl Vault {
    pub(super) fn new(store: Box<dyn KeyStore>) -> Self {
        Self {
            store,
            cipher: OnceCell::new(),
        }
    }

    /// `field` identifies the row and column, so a value copied to another one
    /// cannot be read. `can_create_key` must be false when protected values already
    /// exist: a new key would never open them.
    pub(super) fn protect(
        &self,
        field: &str,
        value: &str,
        can_create_key: impl FnOnce() -> bool,
    ) -> Result<String, VaultError> {
        let cipher = match self.existing_cipher()? {
            Some(cipher) => cipher,
            None if can_create_key() => self.create_cipher()?,
            None => return Err(VaultError::KeyMissing),
        };
        let encrypted = cipher
            .encrypt(&Nonce::from(NONCE), payload(field, value.as_bytes()))
            .map_err(|_| VaultError::Unreadable)?;
        Ok(format!("{PREFIX}{}", STANDARD_NO_PAD.encode(encrypted)))
    }

    pub(super) fn reveal(&self, field: &str, stored: &str) -> Result<String, VaultError> {
        let Some(encoded) = stored.strip_prefix(PREFIX) else {
            return Ok(stored.to_string());
        };
        let encrypted = STANDARD_NO_PAD
            .decode(encoded)
            .map_err(|_| VaultError::Unreadable)?;
        let decrypted = self
            .existing_cipher()?
            .ok_or(VaultError::KeyMissing)?
            .decrypt(&Nonce::from(NONCE), payload(field, &encrypted))
            .map_err(|_| VaultError::Unreadable)?;
        String::from_utf8(decrypted).map_err(|_| VaultError::Unreadable)
    }

    fn existing_cipher(&self) -> Result<Option<&Aes256GcmSiv>, VaultError> {
        if self.cipher.get().is_none() {
            let Some(key) = self.store.load()? else {
                return Ok(None);
            };
            let cipher = Aes256GcmSiv::new_from_slice(&key).map_err(|_| VaultError::KeyMissing)?;
            return Ok(Some(self.cipher.get_or_init(|| cipher)));
        }
        Ok(self.cipher.get())
    }

    fn create_cipher(&self) -> Result<&Aes256GcmSiv, VaultError> {
        let key = Aes256GcmSiv::generate_key(OsRng);
        self.store.save(&key)?;
        // Nothing may be encrypted with a key that would be gone tomorrow.
        if self.store.load()?.as_deref() != Some(key.as_slice()) {
            return Err(VaultError::Unavailable("it did not keep the key".into()));
        }
        Ok(self.cipher.get_or_init(|| Aes256GcmSiv::new(&key)))
    }
}

fn payload<'a>(field: &'a str, message: &'a [u8]) -> Payload<'a, 'a> {
    Payload {
        msg: message,
        aad: field.as_bytes(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::key_store::MemoryKeyStore;
    use super::*;

    fn vault() -> Vault {
        Vault::new(Box::new(MemoryKeyStore::default()))
    }

    #[test]
    fn protected_values_are_unreadable_and_can_be_revealed() {
        let vault = vault();

        let stored = vault.protect("a", "s3cret", || true).expect("protect");

        assert!(stored.starts_with(PREFIX));
        assert!(!stored.contains("s3cret"));
        assert_eq!(vault.reveal("a", &stored).expect("reveal"), "s3cret");
    }

    #[test]
    fn equal_values_of_a_field_are_stored_equally() {
        let vault = vault();
        let protect = |field| vault.protect(field, "s3cret", || true).expect("protect");

        assert_eq!(protect("a"), protect("a"));
        assert_ne!(protect("a"), protect("b"));
    }

    #[test]
    fn values_moved_to_another_field_or_altered_are_rejected() {
        let vault = vault();
        let stored = vault.protect("a", "s3cret", || true).expect("protect");

        assert!(matches!(
            vault.reveal("b", &stored),
            Err(VaultError::Unreadable)
        ));
        assert!(matches!(
            vault.reveal("a", &format!("{stored}AAAA")),
            Err(VaultError::Unreadable)
        ));
    }

    #[test]
    fn a_missing_key_is_not_replaced_when_protected_values_exist() {
        let stored = vault().protect("a", "s3cret", || true).expect("protect");
        let without_key = vault();

        assert!(matches!(
            without_key.reveal("a", &stored),
            Err(VaultError::KeyMissing)
        ));
        assert!(matches!(
            without_key.protect("a", "new", || false),
            Err(VaultError::KeyMissing)
        ));
    }

    #[test]
    fn values_of_older_versions_are_read_as_they_are() {
        assert_eq!(vault().reveal("a", "alice").expect("reveal"), "alice");
    }
}
