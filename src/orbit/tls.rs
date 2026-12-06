//! TLS for the remote-control bridge: a persistent self-signed certificate whose SHA-256
//! fingerprint is pinned by the client. The pairing link carries that fingerprint, so a client
//! trusts exactly this host's key and nothing else — a man in the middle presenting any other
//! certificate fails the handshake, and plaintext/downgrade attempts are refused.
//!
//! The client verifier (`PinnedCertificate`, `client_config`, `fingerprint`) is copied 1:1 from
//! Orbit's `agy-pocket/core/orbit-proto/src/tls.rs` so both sides agree on the scheme; the
//! server identity and its on-disk persistence are added here.

use ring::digest::{SHA256, digest};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, Error, RootCertStore, ServerConfig,
    SignatureScheme,
};
mod identity;
use std::sync::Arc;

/// SHA-256 of a DER certificate as lowercase hex (64 chars) — the value pinned in a pairing link.
pub fn fingerprint(certificate: &[u8]) -> String {
    digest(&SHA256, certificate).as_ref().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The bridge's persistent TLS identity: `(server_config, fingerprint)`. The self-signed cert is
/// generated once and stored next to the config, so the fingerprint — and therefore every
/// pairing link already handed out — stays stable across restarts.
pub fn server_identity() -> Result<(Arc<ServerConfig>, String), String> {
    let dir = crate::config_dir().ok_or("Cannot locate the bridge configuration directory")?;
    server_identity_at(&dir)
}

pub(super) fn server_identity_at(dir: &std::path::Path) -> Result<(Arc<ServerConfig>, String), String> {
    let (cert_der, key_der) = identity::load_or_generate(dir)
        .map_err(|e| format!("Cannot load or save bridge identity in {}: {e}", dir.display()))?;
    let fingerprint = fingerprint(&cert_der);
    let config = ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(cert_der)],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key_der)),
        )
        .map_err(|e| e.to_string())?;
    Ok((Arc::new(config), fingerprint))
}

/// A client config that trusts exactly the pinned certificate fingerprint. (Pinning verifier
/// 1:1 from `orbit-proto/src/tls.rs`.) The Acrux bridge is always a self-signed LAN peer, so a
/// pin is required — there is no public-CA fallback to downgrade to.
pub fn client_config(pin: &str) -> Result<Arc<ClientConfig>, Error> {
    if pin.len() != 64 || !pin.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(Error::General("Invalid TLS certificate fingerprint".into()));
    }
    let builder = ClientConfig::builder();
    let algorithms = builder.crypto_provider().signature_verification_algorithms;
    let config = builder
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(PinnedCertificate {
            fingerprint: pin.to_ascii_lowercase(),
            algorithms,
        }))
        .with_no_client_auth();
    Ok(Arc::new(config))
}

/// A client config that verifies public HTTPS certificates using `webpki-roots` (copied from
/// `agy-pocket/core/orbit-proto/src/tls.rs`, used by Direct HTTPS APIs and `/v1/models` probes).
pub fn public_client_config() -> Arc<ClientConfig> {
    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    Arc::new(ClientConfig::builder().with_root_certificates(roots).with_no_client_auth())
}

// The invitation establishes trust in this certificate. Rustls still verifies that the peer
// holds its private key through the standard TLS handshake signature.
#[derive(Debug)]
struct PinnedCertificate {
    fingerprint: String,
    algorithms: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for PinnedCertificate {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if fingerprint(end_entity.as_ref()) == self.fingerprint {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        sig: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(message, cert, sig, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        sig: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, cert, sig, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_is_64_hex_chars() {
        let fp = fingerprint(b"hello");
        assert_eq!(fp.len(), 64);
        assert!(fp.bytes().all(|b| b.is_ascii_hexdigit()));
        // SHA-256("hello")
        assert_eq!(&fp[..8], "2cf24dba");
    }

    #[test]
    fn pin_accepts_only_the_paired_certificate() {
        let paired = rcgen::generate_simple_self_signed(vec!["acrux-bridge".into()]).unwrap();
        let other = rcgen::generate_simple_self_signed(vec!["acrux-bridge".into()]).unwrap();
        let verifier = PinnedCertificate {
            fingerprint: fingerprint(paired.cert.der()),
            algorithms: ClientConfig::builder().crypto_provider().signature_verification_algorithms,
        };
        let name = ServerName::try_from("acrux-bridge").unwrap();
        let verify = |cert| verifier.verify_server_cert(cert, &[], &name, &[], UnixTime::now());
        assert!(verify(paired.cert.der()).is_ok());
        assert!(verify(other.cert.der()).is_err());
    }

    #[test]
    fn pin_must_be_well_formed() {
        assert!(client_config("tooshort").is_err());
        assert!(client_config(&"zz".repeat(32)).is_err());
        assert!(client_config(&"ab".repeat(32)).is_ok());
    }
}
