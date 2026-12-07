//! Shared TLS configuration for HTTP and WebSocket connectors.
//!
//! Installs aws-lc-rs with `X25519MLKEM768` promoted to first preference so
//! TLS 1.3 handshakes send a hybrid post-quantum key share in the initial
//! ClientHello, while keeping classical `X25519` / `secp256r1` / `secp384r1`
//! fallbacks for legacy FinTS and bank servers.

#[cfg(not(target_os = "android"))]
use std::io::{self, Write};
use std::sync::Arc;
#[cfg(not(target_os = "android"))]
use std::sync::{Mutex, PoisonError};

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
    static CONFIG: Mutex<Option<Arc<ClientConfig>>> = Mutex::new(None);
    cached_tls_config(&CONFIG, || {
        ensure_pqc_provider();
        let provider = Arc::new(pqc_provider());
        ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| CoreError::Network {
                message: format!("TLS protocol versions: {e}"),
            })?
            .with_platform_verifier()
            .map_err(|e| CoreError::Network {
                message: format!("TLS platform verifier: {e}"),
            })
            .map(|cfg| cfg.with_no_client_auth())
    })
}

/// Serialize initialization and leave the cache empty when the verifier fails.
#[cfg(not(target_os = "android"))]
fn cached_tls_config(
    cache: &Mutex<Option<Arc<ClientConfig>>>,
    build: impl FnOnce() -> CoreResult<ClientConfig>,
) -> CoreResult<Arc<ClientConfig>> {
    let mut cached = cache.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(config) = cached.as_ref() {
        return Ok(Arc::clone(config));
    }
    let config = Arc::new(build()?);
    *cached = Some(Arc::clone(&config));
    Ok(config)
}

/// Attaches the shared PQC `ClientConfig` to a `reqwest::ClientBuilder`.
///
/// With `tls_backend_preconfigured`, reqwest uses the supplied rustls
/// configuration directly. It ignores TLS builder options such as
/// `tls_certs_merge` and `tls_version_min` regardless of call order.
/// For HTTPS over TCP, ALPN also comes from the supplied configuration. Define
/// any connector-specific TLS policy when building the rustls configuration.
///
/// On Android or after a shared TLS initialization error, this returns the
/// supplied builder with its existing TLS settings.
pub(crate) fn configure_reqwest(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    ensure_pqc_provider();
    #[cfg(not(target_os = "android"))]
    let builder = apply_reqwest_tls(builder, shared_tls_config(), io::stderr());
    builder
}

#[cfg(not(target_os = "android"))]
fn apply_reqwest_tls(
    builder: reqwest::ClientBuilder,
    config: CoreResult<Arc<ClientConfig>>,
    mut diagnostics: impl Write,
) -> reqwest::ClientBuilder {
    match config {
        Ok(cfg) => builder.tls_backend_preconfigured((*cfg).clone()),
        Err(_) => {
            let _ = writeln!(
                diagnostics,
                "connectors: shared TLS configuration unavailable; falling back to reqwest TLS defaults"
            );
            builder
        }
    }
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
mod tests {
    use super::*;

    #[test]
    fn connector_tls_prefers_hybrid_mlkem768_with_classical_fallback() {
        let config = shared_tls_config().expect("shared connector TLS configuration");
        let provider = config.crypto_provider();

        let groups: Vec<NamedGroup> = provider.kx_groups.iter().map(|g| g.name()).collect();

        assert_eq!(
            groups.first().copied(),
            Some(NamedGroup::X25519MLKEM768),
            "hybrid PQC group X25519MLKEM768 must be preferred first, got: {groups:?}"
        );
        assert!(
            groups.contains(&NamedGroup::X25519) && groups.contains(&NamedGroup::secp256r1),
            "classical fallback groups must remain enabled for legacy bank servers"
        );
    }
}

#[cfg(all(test, not(target_os = "android")))]
mod fallback_tests {
    use super::*;

    #[test]
    fn shared_tls_cache_retries_after_failure_and_reuses_success() {
        let cache = Mutex::new(None);
        let failed = cached_tls_config(&cache, || {
            Err(CoreError::Network {
                message: "simulated platform verifier failure".into(),
            })
        });
        assert!(matches!(failed, Err(CoreError::Network { .. })));

        let recovered = cached_tls_config(&cache, || {
            Ok(
                ClientConfig::builder_with_provider(Arc::new(pqc_provider()))
                    .with_safe_default_protocol_versions()
                    .unwrap()
                    .with_root_certificates(rustls::RootCertStore::empty())
                    .with_no_client_auth(),
            )
        })
        .expect("a later initialization can recover");
        let reused = cached_tls_config(&cache, || panic!("the successful config is cached"))
            .expect("reuse the successful TLS config");
        assert!(Arc::ptr_eq(&recovered, &reused));
    }

    #[test]
    fn reqwest_tls_fallback_logs_warning_without_error_details() {
        let mut diagnostics = Vec::new();
        let builder = apply_reqwest_tls(
            reqwest::Client::builder(),
            Err(CoreError::Network {
                message: "simulated platform verifier failure".into(),
            }),
            &mut diagnostics,
        );

        assert_eq!(
            String::from_utf8(diagnostics).unwrap(),
            "connectors: shared TLS configuration unavailable; falling back to reqwest TLS defaults\n"
        );
        builder.build().expect("fallback client can still be built");
    }
}
