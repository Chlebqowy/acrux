//! The phones that were let in: only a hash of each one's token is kept. Read from disk on every
//! check, so tabs and restarts agree and "Forget" works at once.

use std::path::{Path, PathBuf};

use anyhow::Result;
use ring::rand::{SecureRandom, SystemRandom};

use super::tls::{hex, sha256_hex, write_private};

fn path(dir: &Path) -> PathBuf {
    dir.join("remote-devices.json")
}

fn hashes(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(path(dir)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    SystemRandom::new().fill(&mut bytes).map_err(|_| anyhow::anyhow!("No random numbers from the system"))?;
    Ok(bytes)
}

/// 64 hex digits: Orbit's format for invitations and tokens.
pub fn secret() -> Result<String> {
    Ok(hex(&random::<32>()?))
}

/// Makes and remembers a token for one more phone.
pub fn add(dir: &Path) -> Result<String> {
    let token = secret()?;
    let mut all = hashes(dir);
    all.push(sha256_hex(token.as_bytes()));
    write_private(&path(dir), &serde_json::to_string(&all)?)?;
    Ok(token)
}

pub fn knows(dir: &Path, token: &str) -> bool {
    !token.is_empty() && hashes(dir).contains(&sha256_hex(token.as_bytes()))
}

pub fn count(dir: &Path) -> usize {
    hashes(dir).len()
}

pub fn forget_all(dir: &Path) -> Result<()> {
    match std::fs::remove_file(path(dir)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}
