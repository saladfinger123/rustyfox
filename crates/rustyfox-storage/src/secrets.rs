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
