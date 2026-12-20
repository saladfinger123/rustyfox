use std::sync::Arc;

use rustls::{ClientConfig, RootCertStore};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum TlsError {
    #[error("failed to load native OS root certificates: {0}")]
    NativeCerts(String),
}

/// Build a pure-Rust `rustls::ClientConfig` backed by Windows native certificate store.
pub fn build_client_config() -> Result<Arc<ClientConfig>, TlsError> {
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
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| TlsError::NativeCerts(e.to_string()))?
        .with_root_certificates(root_store)
        .with_no_client_auth();
    Ok(Arc::new(config))
}
