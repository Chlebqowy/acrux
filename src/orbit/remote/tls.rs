//! This computer's TLS identity, and the certificate-pinned WebSocket connect (copied from
//! agy-pocket `core/orbit-proto/src/tls.rs`).

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use ring::digest::{SHA256, digest};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{CertificateError, ClientConfig, DigitallySignedStruct, Error, RootCertStore, ServerConfig, SignatureScheme};
use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::http::Request;
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream, client_async_tls_with_config};

pub type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(digest(&SHA256, bytes).as_ref())
}

/// Writes a secret file readable by this user only.
pub fn write_private(path: &Path, text: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    std::io::Write::write_all(&mut options.open(path)?, text.as_bytes())?;
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct Identity {
    certificate: Vec<u8>,
    key: Vec<u8>,
}

/// The server's TLS setup and certificate fingerprint. The self-signed certificate is made once
/// and kept in `dir`, so linked phones keep trusting it.
pub fn server_identity(dir: &Path) -> Result<(Arc<ServerConfig>, String)> {
    let path = dir.join("remote-identity.json");
    let identity: Identity = match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).with_context(|| format!("{} is damaged", path.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let made = rcgen::generate_simple_self_signed(vec!["Acrux".to_owned()])?;
            let identity = Identity { certificate: made.cert.der().to_vec(), key: made.signing_key.serialize_der() };
            write_private(&path, &serde_json::to_string(&identity)?)?;
            identity
        }
        Err(e) => return Err(e).with_context(|| format!("Could not read {}", path.display())),
    };
    let fingerprint = sha256_hex(&identity.certificate);
    let config = ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(identity.certificate)],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(identity.key)),
        )?;
    Ok((Arc::new(config), fingerprint))
}

// `ring`, as Orbit's own client uses: the replacement (aws-lc) needs a C toolchain to build.
#[allow(deprecated)]
fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn client_config(pin: Option<&str>) -> Result<Arc<ClientConfig>, Error> {
    let builder = ClientConfig::builder_with_provider(provider()).with_safe_default_protocol_versions()?;
    let algorithms = provider().signature_verification_algorithms;
    let config = match pin {
        Some(pin) => {
            if pin.len() != 64 || !pin.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err(Error::General("Invalid TLS certificate fingerprint".into()));
            }
            builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(Pinned { fingerprint: pin.to_ascii_lowercase(), algorithms }))
                .with_no_client_auth()
        }
        None => builder
            .with_root_certificates(RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned()))
            .with_no_client_auth(),
    };
    Ok(Arc::new(config))
}

// The pairing link establishes trust in this certificate. Rustls still verifies that the peer
// holds its private key through the standard TLS handshake signature.
#[derive(Debug)]
struct Pinned {
    fingerprint: String,
    algorithms: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if sha256_hex(end_entity.as_ref()) == self.fingerprint {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure))
        }
    }

    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, sig: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(message, cert, sig, &self.algorithms)
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, sig: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, cert, sig, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// Opens a WebSocket to a bridge: `wss://` (pinned to `pin` when given), or `ws://` to this
/// machine only. Orbit's rule: nothing leaves the computer unencrypted.
pub async fn connect(request: Request<()>, pin: Option<&str>) -> Result<Socket> {
    let uri = request.uri();
    let host = uri.host().context("The bridge address has no host.")?.trim_matches(['[', ']']);
    let loopback = host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
    let secure = match uri.scheme_str() {
        Some("wss") => true,
        Some("ws") if pin.is_none() && loopback => false,
        _ => bail!("Links to another device need HTTPS. Get a new pairing link from it."),
    };
    let port = uri.port_u16().unwrap_or(if secure { 443 } else { 80 });
    let stream = TcpStream::connect((host, port)).await?;
    if !secure && !stream.peer_addr().is_ok_and(|addr| addr.ip().is_loopback()) {
        bail!("Unencrypted bridge traffic is only allowed on this computer.");
    }
    let connector = if secure { Connector::Rustls(client_config(pin)?) } else { Connector::Plain };
    let (socket, _) = client_async_tls_with_config(request, stream, None, Some(connector)).await?;
    Ok(socket)
}
