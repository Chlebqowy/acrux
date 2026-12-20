//! Interlock with the Linux screen helper, across tabs and desktop processes.
use anyhow::{Context, Result};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{SocketAddr, UnixListener};

pub(super) fn acquire() -> Result<UnixListener> {
    let uid = std::fs::metadata("/proc/self")?.uid();
    bind(&format!("acrux-screen-{uid}"))
        .context("Cannot start sharing. Stop screen control or another sharing session first.")
}

fn bind(name: &str) -> std::io::Result<UnixListener> {
    UnixListener::bind_addr(&SocketAddr::from_abstract_name(name)?)
}

#[test]
fn exclusion_is_atomic_and_ends_on_close() {
    let name = format!("acrux-test-{}", std::process::id());
    let guard = bind(&name).unwrap();
    assert_eq!(bind(&name).unwrap_err().kind(), std::io::ErrorKind::AddrInUse);
    drop(guard);
    bind(&name).unwrap();
}
