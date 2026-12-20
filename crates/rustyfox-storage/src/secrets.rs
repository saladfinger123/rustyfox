use std::{collections::HashMap, sync::Mutex};

use thiserror::Error;

const SERVICE_NAME: &str = "RustyFox";

#[derive(Debug, Error)]
pub enum SecretError {
    #[error("secret not found: {0}")]
    NotFound(String),
    #[error("credential store error: {0}")]
    Backend(String),
}

pub trait SecretStore: Send + Sync {
    fn set(&self, key: &str, secret: &str) -> Result<(), SecretError>;
    fn get(&self, key: &str) -> Result<String, SecretError>;
    fn delete(&self, key: &str) -> Result<(), SecretError>;
}

/// Windows Credential Manager backed secret store (`CredReadW` / `CredWriteW`).
#[derive(Debug, Default)]
pub struct WindowsCredentialStore;

impl SecretStore for WindowsCredentialStore {
    fn set(&self, key: &str, secret: &str) -> Result<(), SecretError> {
        let entry = keyring::Entry::new(SERVICE_NAME, key)
            .map_err(|e| SecretError::Backend(e.to_string()))?;
        entry
            .set_password(secret)
            .map_err(|e| SecretError::Backend(e.to_string()))
    }

    fn get(&self, key: &str) -> Result<String, SecretError> {
        let entry = keyring::Entry::new(SERVICE_NAME, key)
            .map_err(|e| SecretError::Backend(e.to_string()))?;
        match entry.get_password() {
            Ok(v) => Ok(v),
            Err(keyring::Error::NoEntry) => Err(SecretError::NotFound(key.to_string())),
            Err(e) => Err(SecretError::Backend(e.to_string())),
        }
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        let entry = keyring::Entry::new(SERVICE_NAME, key)
            .map_err(|e| SecretError::Backend(e.to_string()))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(SecretError::Backend(e.to_string())),
        }
    }
}

/// In-memory secret store for headless tests and `rust-anything` app-replay runs.
#[derive(Debug, Default)]
pub struct MemorySecretStore {
    map: Mutex<HashMap<String, String>>,
}

impl SecretStore for MemorySecretStore {
    fn set(&self, key: &str, secret: &str) -> Result<(), SecretError> {
        let mut g = self
            .map
            .lock()
            .map_err(|e| SecretError::Backend(e.to_string()))?;
        g.insert(key.to_string(), secret.to_string());
        Ok(())
    }

    fn get(&self, key: &str) -> Result<String, SecretError> {
        let g = self
            .map
            .lock()
            .map_err(|e| SecretError::Backend(e.to_string()))?;
        g.get(key)
            .cloned()
            .ok_or_else(|| SecretError::NotFound(key.to_string()))
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        let mut g = self
            .map
            .lock()
            .map_err(|e| SecretError::Backend(e.to_string()))?;
        g.remove(key);
        Ok(())
    }
}
