//! TLS to a `turns:` server: TLS 1.3 with X25519MLKEM768 only.

use std::sync::Arc;

use rustls::pki_types::CertificateDer;
use rustls::{ClientConfig, RootCertStore};

/// The ALPN of TURN over TLS (RFC 7443).
pub(super) const ALPN: &[u8] = b"stun.turn";

/// The TLS configuration for `turns:` relays: TLS 1.3, X25519MLKEM768 only, the Mozilla
/// roots and `extra` (DER certificates the application trusts).
///
/// # Errors
/// An `extra` certificate that does not parse, as text naming nothing in it.
pub(crate) fn tls_config(extra: &[Vec<u8>]) -> Result<Arc<ClientConfig>, String> {
    let mut provider = rustls::crypto::aws_lc_rs::default_provider();
    provider.kx_groups = vec![rustls::crypto::aws_lc_rs::kx_group::X25519MLKEM768];
    let mut roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    for der in extra {
        roots
            .add(CertificateDer::from(der.clone()))
            .map_err(|_| "a TURN certificate authority the application gave did not parse")?;
    }
    let mut config = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| format!("TLS: {e}"))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![ALPN.to_vec()];
    Ok(Arc::new(config))
}

/// Why a TCP or TLS connection to a TURN server failed; names no address or secret.
pub(super) fn tls_failure(e: &rustls::Error) -> &'static str {
    match e {
        rustls::Error::InvalidCertificate(_) => {
            "the host's TURN relay over TLS gave a certificate that did not verify"
        }
        rustls::Error::AlertReceived(_) | rustls::Error::PeerIncompatible(_) => {
            "the host's TURN relay over TLS refused the handshake (it needs TLS 1.3 with the \
             post-quantum X25519MLKEM768 key exchange)"
        }
        _ => "the TLS connection to the host's TURN relay failed",
    }
}
