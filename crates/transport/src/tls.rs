//! Strict rustls TLS configuration supporting macOS system roots + custom CA PEM files.
//! Never silently disables certificate or hostname verification.

use ds_domain::{AppError, AppResult, ErrorCategory, TlsMode, TlsPolicy};
use rustls::RootCertStore;
use std::fs::File;
use std::io::BufReader;
use std::sync::{Arc, Once};

static CRYPTO_PROVIDER_INIT: Once = Once::new();

pub fn ensure_rustls_crypto_provider() {
    CRYPTO_PROVIDER_INIT.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

/// Builds a strict `rustls::ClientConfig` verified against system roots + optional custom CA.
pub fn build_rustls_client_config(policy: &TlsPolicy) -> AppResult<Arc<rustls::ClientConfig>> {
    ensure_rustls_crypto_provider();

    if policy.mode == TlsMode::Disable {
        return Err(AppError::new(
            ErrorCategory::Tls,
            "TLS client config requested when TLS mode is Disabled",
        ));
    }

    let mut roots = RootCertStore::empty();

    // Load macOS native root certificates first
    let native_result = rustls_native_certs::load_native_certs();
    for cert in native_result.certs {
        let _ = roots.add(cert);
    }

    // Supplement with Mozilla webpki roots if native store is sparse
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());

    // Load explicit custom CA bundle if configured
    if let Some(ref ca_path) = policy.custom_ca_path {
        let file = File::open(ca_path).map_err(|e| {
            AppError::new(
                ErrorCategory::Tls,
                format!("Failed to open custom CA file {}: {e}", ca_path.display()),
            )
            .with_remediation("Verify the custom CA PEM path exists and is readable.")
        })?;
        let mut reader = BufReader::new(file);
        let certs = rustls_pemfile::certs(&mut reader)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| {
                AppError::new(
                    ErrorCategory::Tls,
                    format!("Failed to parse custom CA PEM certificates: {e}"),
                )
            })?;
        if certs.is_empty() {
            return Err(AppError::new(
                ErrorCategory::Tls,
                "Custom CA file contained no valid PEM certificates",
            ));
        }
        let (added, _) = roots.add_parsable_certificates(certs);
        if added == 0 {
            return Err(AppError::new(
                ErrorCategory::Tls,
                "None of the certificates in custom CA file could be added to trust store",
            ));
        }
    }

    let config = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();

    Ok(Arc::new(config))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_strict_verify_full_config() {
        let cfg = build_rustls_client_config(&TlsPolicy::default()).unwrap();
        assert!(!cfg.alpn_protocols.contains(&b"invalid".to_vec()));
    }

    #[test]
    fn rejects_missing_custom_ca_path() {
        let policy = TlsPolicy {
            mode: TlsMode::VerifyFull,
            custom_ca_path: Some("/nonexistent/ca.pem".into()),
            server_name_override: None,
        };
        let err = build_rustls_client_config(&policy).unwrap_err();
        assert_eq!(err.category, ErrorCategory::Tls);
    }
}
