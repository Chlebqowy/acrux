//! The devices that were let in: only a hash of each one's token is kept. Read from disk on
//! every check, so tabs and restarts agree and "Forget" works at once.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use ring::digest::{SHA256, digest};
use tokio::sync::broadcast;

const FILE: &str = "remote-devices.json";
static WRITE: Mutex<()> = Mutex::new(());
static FORGOTTEN: LazyLock<broadcast::Sender<PathBuf>> = LazyLock::new(|| broadcast::channel(4).0);

/// 64 random hex digits: Orbit's format for invitations and device tokens.
pub fn secret() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|error| format!("No random numbers from the system: {error}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn hash(token: &str) -> String {
    digest(&SHA256, token.as_bytes()).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn hashes(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join(FILE)).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

/// How many devices have a token (only hashes are kept, so they have no names).
pub fn count(dir: &Path) -> usize {
    hashes(dir).len()
}

/// Makes and remembers a token for one more device.
pub fn add(dir: &Path) -> Result<String, String> {
    let token = secret()?;
    let _guard = WRITE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut all = hashes(dir);
    all.push(hash(&token));
    let save = || -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(serde_json::to_string(&all)?.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(dir.join(FILE))?;
        Ok(())
    };
    save().map_err(|error| format!("Could not remember the device: {error}"))?;
    Ok(token)
}

pub fn knows(dir: &Path, token: &str) -> bool {
    // Hashes are compared, so timing says nothing about the token.
    !token.is_empty() && hashes(dir).contains(&hash(token))
}

/// Revokes every device's token and tells running servers to drop their connections.
pub fn forget_all(dir: &Path) -> Result<(), String> {
    let _guard = WRITE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    match std::fs::remove_file(dir.join(FILE)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            return Err(format!("Could not forget the devices: {error}"));
        }
        _ => {}
    }
    let _ = FORGOTTEN.send(dir.to_path_buf());
    Ok(())
}

/// Resolves each time `forget_all` runs for the directory it is given.
pub struct Revocations(broadcast::Receiver<PathBuf>);

pub fn revocations() -> Revocations {
    Revocations(FORGOTTEN.subscribe())
}

impl Revocations {
    pub async fn next(&mut self, dir: &Path) {
        loop {
            match self.0.recv().await {
                Ok(forgotten) if forgotten != dir => {}
                _ => return,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_device_has_its_own_token_until_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let (first, second) = (add(dir.path()).unwrap(), add(dir.path()).unwrap());
        assert_ne!(first, second);
        assert!(knows(dir.path(), &first) && knows(dir.path(), &second));
        assert!(!knows(dir.path(), "") && !knows(dir.path(), "guess"));
        assert!(!std::fs::read_to_string(dir.path().join(FILE)).unwrap().contains(&first));
        forget_all(dir.path()).unwrap();
        assert!(!knows(dir.path(), &first));
        forget_all(dir.path()).unwrap();
    }
}
