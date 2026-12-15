//! Transport policy for outbound Naron bridge connections.

use anyhow::{Context, Result, ensure};
use std::net::IpAddr;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use url::{Host, Position, Url};

pub(super) trait BridgeStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> BridgeStream for T {}

pub(super) struct Endpoint {
    host: String,
    port: u16,
    secure: bool,
    pub authority: String,
}

impl Endpoint {
    pub fn parse(address: &str) -> Result<Self> {
        let address = address.trim();
        let url = if address.contains("://") {
            Url::parse(address)
        } else {
            Url::parse(&format!("http://{address}"))
        }.context("Invalid Naron bridge address")?;
        let secure = match url.scheme() {
            "https" | "wss" => true,
            "http" | "ws" => false,
            _ => anyhow::bail!("Use an HTTP or HTTPS Naron bridge address"),
        };
        ensure!(url.username().is_empty() && url.password().is_none()
            && url.query().is_none() && url.fragment().is_none() && url.path() == "/",
            "Enter the bridge's base address without credentials or a path");
        let host = match url.host().context("Naron bridge address has no host")? {
            Host::Ipv4(ip) => ip.to_string(),
            Host::Ipv6(ip) => ip.to_string(),
            Host::Domain(host) => host.to_owned(),
        };
        ensure!(secure || host == "localhost" || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback()),
            "LAN peers require HTTPS. Pair again with the peer's secure pairing link.");
        Ok(Self {
            host,
            port: url.port_or_known_default().context("Naron bridge address has no port")?,
            secure,
            authority: url[Position::BeforeHost..Position::AfterPort].to_owned(),
        })
    }

    pub async fn connect(&self, fingerprint: Option<&str>) -> Result<Box<dyn BridgeStream>> {
        ensure!(self.secure || fingerprint.is_none(), "A pinned Naron bridge requires HTTPS");
        #[cfg(test)]
        if self.secure && let Some(stream) = super::test_loopback::connect(&self.host, self.port) {
            return self.secure_stream(stream, fingerprint).await;
        }
        let stream = TcpStream::connect((self.host.as_str(), self.port))
            .await.context("Could not reach the Naron bridge")?;
        if self.secure {
            return self.secure_stream(stream, fingerprint).await;
        }
        ensure!(stream.peer_addr()?.ip().is_loopback(), "Plain HTTP is only available for loopback forwarding");
        Ok(Box::new(stream))
    }

    async fn secure_stream(&self, stream: impl BridgeStream + 'static, fingerprint: Option<&str>) -> Result<Box<dyn BridgeStream>> {
        let config = match fingerprint {
            Some(pin) => crate::orbit::tls::client_config(pin)?,
            None => crate::orbit::tls::public_client_config(),
        };
        let name = rustls::pki_types::ServerName::try_from(self.host.clone())?;
        let tls = tokio_rustls::TlsConnector::from(config)
            .connect(name, stream).await.context("Could not verify the Naron bridge certificate")?;
        Ok(Box::new(tls))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_uses_plaintext() {
        assert!(Endpoint::parse("http://127.0.0.1:8787").is_ok());
        assert!(Endpoint::parse("http://[::1]:8787").is_ok());
        assert!(Endpoint::parse("http://192.0.2.1:8787").is_err());
        assert!(Endpoint::parse("https://192.0.2.1:8787").is_ok());
    }
}
