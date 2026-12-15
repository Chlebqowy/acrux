//! Test-only transport for environments that deny loopback socket creation.
//! Prefer TCP. Only ephemeral localhost listeners can fall back to duplex IO.
use super::transport::BridgeStream;
use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::sync::{LazyLock, Mutex};
use tokio::io::DuplexStream;
use tokio::net::TcpListener;
use tokio::sync::mpsc;

type Routes = HashMap<u16, mpsc::UnboundedSender<DuplexStream>>;
static ROUTES: LazyLock<Mutex<Routes>> = LazyLock::new(Default::default);

pub(super) enum Listener {
    Tcp(TcpListener),
    Memory(SocketAddr, mpsc::UnboundedReceiver<DuplexStream>),
}

impl Listener {
    pub async fn bind(mut address: SocketAddr) -> io::Result<Self> {
        match TcpListener::bind(address).await {
            Ok(listener) => return Ok(Self::Tcp(listener)),
            Err(error)
                if error.kind() == io::ErrorKind::PermissionDenied
                    && address == SocketAddr::from(([127, 0, 0, 1], 0)) => {}
            Err(error) => return Err(error),
        }
        let (tx, rx) = mpsc::unbounded_channel();
        let mut routes = ROUTES.lock().unwrap();
        let port = (49152..=u16::MAX)
            .find(|port| !routes.contains_key(port))
            .ok_or_else(|| io::Error::other("no available test listener"))?;
        address.set_port(port);
        routes.insert(port, tx);
        Ok(Self::Memory(address, rx))
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        match self {
            Self::Tcp(listener) => listener.local_addr(),
            Self::Memory(address, _) => Ok(*address),
        }
    }

    pub async fn accept(&mut self) -> io::Result<(Box<dyn BridgeStream>, SocketAddr)> {
        match self {
            Self::Tcp(listener) => {
                let (stream, peer) = listener.accept().await?;
                Ok((Box::new(stream), peer))
            }
            Self::Memory(address, rx) => {
                let stream = rx.recv().await.ok_or(io::ErrorKind::NotConnected)?;
                Ok((Box::new(stream), *address))
            }
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        if let Self::Memory(address, _) = self {
            ROUTES.lock().unwrap().remove(&address.port());
        }
    }
}

pub(super) fn connect(host: &str, port: u16) -> Option<DuplexStream> {
    if host != "127.0.0.1" {
        return None;
    }
    let routes = ROUTES.lock().unwrap();
    let route = routes.get(&port)?;
    let (client, server) = tokio::io::duplex(64 * 1024);
    route.send(server).ok()?;
    Some(client)
}
