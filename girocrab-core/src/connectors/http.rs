//! Shared TLS configuration for HTTP and WebSocket connectors.
//!
//! Installs aws-lc-rs with `X25519MLKEM768` promoted to first preference so
//! TLS 1.3 handshakes send a hybrid post-quantum key share in the initial
//! ClientHello, while keeping classical `X25519` / `secp256r1` / `secp384r1`
//! fallbacks for legacy FinTS and bank servers.

use std::sync::Arc;
#[cfg(not(target_os = "android"))]
use std::sync::OnceLock;

use rustls::NamedGroup;
use rustls::crypto::{CryptoProvider, aws_lc_rs};
#[cfg(not(target_os = "android"))]
use {rustls::ClientConfig, rustls_platform_verifier::BuilderVerifierExt};

#[cfg(not(target_os = "android"))]
use crate::error::CoreError;
use crate::error::CoreResult;

/// Builds the `aws-lc-rs` crypto provider with `X25519MLKEM768` placed ahead
/// of classical ECDHE groups (`rustls` 0.23 puts `X25519` first by default,
/// which prevents negotiating ML-KEM against servers that support both).
pub(crate) fn pqc_provider() -> CryptoProvider {
    let mut provider = aws_lc_rs::default_provider();
    provider
        .kx_groups
        .sort_by_key(|g| usize::from(g.name() != NamedGroup::X25519MLKEM768));
    provider
}

/// Ensures the PQC-preferring `aws-lc-rs` provider is installed process-wide.
pub(crate) fn ensure_pqc_provider() {
    let _ = CryptoProvider::install_default(pqc_provider());
}

/// Shared `ClientConfig` backed by [`pqc_provider`] and the OS certificate verifier.
#[cfg(not(target_os = "android"))]
pub(crate) fn shared_tls_config() -> CoreResult<Arc<ClientConfig>> {
    static CONFIG: OnceLock<Result<Arc<ClientConfig>, String>> = OnceLock::new();
    let res = CONFIG.get_or_init(|| {
        ensure_pqc_provider();
        let provider = Arc::new(pqc_provider());
        ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| format!("TLS protocol versions: {e}"))?
            .with_platform_verifier()
            .map_err(|e| format!("TLS platform verifier: {e}"))
            .map(|cfg| Arc::new(cfg.with_no_client_auth()))
    });

    let config = res
        .as_ref()
        .map(Arc::clone)
        .map_err(|msg| CoreError::Network {
            message: msg.clone(),
        })?;
    #[cfg(test)]
    let config = tests::with_loopback_ca(config);
    Ok(config)
}

/// Attaches the shared PQC `ClientConfig` to a `reqwest::ClientBuilder`.
pub(crate) fn configure_reqwest(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    ensure_pqc_provider();
    #[cfg(not(target_os = "android"))]
    if let Ok(cfg) = shared_tls_config() {
        return builder.tls_backend_preconfigured((*cfg).clone());
    }
    builder
}

/// Returns the shared rustls connector for WebSocket connections.
pub(crate) fn ws_connector() -> CoreResult<Option<tokio_tungstenite::Connector>> {
    ensure_pqc_provider();
    #[cfg(not(target_os = "android"))]
    {
        Ok(Some(tokio_tungstenite::Connector::Rustls(
            shared_tls_config()?,
        )))
    }
    #[cfg(target_os = "android")]
    {
        Ok(None)
    }
}

#[cfg(all(test, not(target_os = "android")))]
mod tests;

#[test]
fn active_providers_prefer_hybrid_mlkem768_with_classical_fallback() {
    fn assert_groups(provider: &CryptoProvider) {
        let groups: Vec<_> = provider
            .kx_groups
            .iter()
            .map(|group| group.name())
            .collect();
        assert_eq!(groups.first(), Some(&NamedGroup::X25519MLKEM768));
        assert!(groups.contains(&NamedGroup::X25519) && groups.contains(&NamedGroup::secp256r1));
    }

    ensure_pqc_provider();
    assert_groups(CryptoProvider::get_default().expect("process TLS provider"));

    #[cfg(not(target_os = "android"))]
    assert_groups(shared_tls_config().unwrap().crypto_provider());
}
