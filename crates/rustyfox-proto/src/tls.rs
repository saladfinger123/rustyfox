use std::sync::{Arc, Mutex};

use rustls::{ClientConfig, RootCertStore};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum TlsError {
    #[error("failed to load native OS root certificates: {0}")]
    NativeCerts(String),
}

static CACHED_CLIENT_CONFIG: Mutex<Option<Arc<ClientConfig>>> = Mutex::new(None);

/// Build (or return cached) pure-Rust `rustls::ClientConfig` backed by Windows native certificate store.
pub fn build_client_config() -> Result<Arc<ClientConfig>, TlsError> {
    if let Ok(guard) = CACHED_CLIENT_CONFIG.lock()
        && let Some(cfg) = guard.as_ref()
    {
        return Ok(Arc::clone(cfg));
    }

    let mut root_store = RootCertStore::empty();
    let result = rustls_native_certs::load_native_certs();
    let mut added = 0usize;
    for cert in result.certs {
        if root_store.add(cert).is_ok() {
            added += 1;
        }
    }
    if added == 0 {
        let err_msg = result
            .errors
            .into_iter()
            .map(|e| e.to_string())
            .collect::<Vec<_>>()
            .join("; ");
        return Err(TlsError::NativeCerts(err_msg));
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
