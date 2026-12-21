use std::sync::{Arc, Mutex};

use rustls::{ClientConfig, RootCertStore};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum TlsError {
    #[error("failed to load native OS root certificates: {0}")]
    NativeCerts(String),
}

static CACHED_CLIENT_CONFIG: Mutex<Option<Arc<ClientConfig>>> = Mutex::new(None);
static CACHED_ROOT_DERS: Mutex<Option<Vec<Vec<u8>>>> = Mutex::new(None);

/// Load and validate native OS root certificates as DER blobs, skipping invalid entries.
pub fn load_validated_native_cert_ders() -> Result<Vec<Vec<u8>>, TlsError> {
    if let Ok(guard) = CACHED_ROOT_DERS.lock()
        && let Some(ders) = guard.as_ref()
    {
        return Ok(ders.clone());
    }
    let mut root_store = RootCertStore::empty();
    let result = rustls_native_certs::load_native_certs();
    let mut valid_ders = Vec::with_capacity(result.certs.len());
    for cert in result.certs {
        if root_store.add(cert.clone()).is_ok() {
            valid_ders.push(cert.as_ref().to_vec());
        }
    }
    if valid_ders.is_empty() {
        let err_msg = result
            .errors
            .into_iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("; ");
        return Err(TlsError::NativeCerts(err_msg));
    }
    if let Ok(mut guard) = CACHED_ROOT_DERS.lock() {
        *guard = Some(valid_ders.clone());
    }
    Ok(valid_ders)
}

/// Build (or return cached) pure-Rust `rustls::ClientConfig` backed by Windows native certificate store.
pub fn build_client_config() -> Result<Arc<ClientConfig>, TlsError> {
    if let Ok(guard) = CACHED_CLIENT_CONFIG.lock()
        && let Some(cfg) = guard.as_ref()
    {
        return Ok(Arc::clone(cfg));
    }

    let valid_ders = load_validated_native_cert_ders()?;
    let mut root_store = RootCertStore::empty();
    for der in valid_ders {
        let _ = root_store.add(der.into());
    }

    // rustls 0.23.49 deprecates ring's default_provider in favor of aws-lc-rs (PQ),
    // but ring compiles cleanly on aarch64-pc-windows-msvc without CMake/Perl/NASM.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = Arc::new(
        ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| TlsError::NativeCerts(e.to_string()))?
            .with_root_certificates(root_store)
            .with_no_client_auth(),
    );
    if let Ok(mut guard) = CACHED_CLIENT_CONFIG.lock() {
        *guard = Some(Arc::clone(&config));
    }
    Ok(config)
}
