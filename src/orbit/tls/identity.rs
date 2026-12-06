use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use tempfile::NamedTempFile;

const CERT: &str = "bridge-cert.der";
const KEY: &str = "bridge-key.der";

fn present(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(true),
        Ok(_) => Err(io::Error::other(format!("{} must be a regular file", path.display()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

#[cfg(unix)]
fn restrict_key(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
}

#[cfg(windows)]
fn restrict_key(path: &Path) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    // Replace the entire DACL, including inherited grants. Pass the path as data.
    let system =
        std::env::var_os("SystemRoot").ok_or_else(|| io::Error::other("Missing SystemRoot"))?;
    let shell = Path::new(&system).join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let script = r#"
        $ErrorActionPreference = 'Stop'
        $acl = New-Object System.Security.AccessControl.FileSecurity
        $acl.SetAccessRuleProtection($true, $false)
        $sid = [System.Security.Principal.WindowsIdentity]::GetCurrent().User
        $rule = [System.Security.AccessControl.FileSystemAccessRule]::new($sid, 'FullControl', 'Allow')
        $acl.AddAccessRule($rule)
        [System.IO.File]::SetAccessControl($env:ACRUX_BRIDGE_KEY_PATH, $acl)
    "#;
    let out = std::process::Command::new(shell)
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("ACRUX_BRIDGE_KEY_PATH", path)
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .output()?;
    if out.status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "Cannot restrict bridge key access: {}",
            String::from_utf8_lossy(&out.stderr)
        )))
    }
}

fn stage(dir: &Path, bytes: &[u8], private: bool) -> io::Result<NamedTempFile> {
    let mut file = NamedTempFile::new_in(dir)?;
    if private {
        restrict_key(file.path())?;
    }
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    Ok(file)
}

pub(super) fn load_or_generate(dir: &Path) -> io::Result<(Vec<u8>, Vec<u8>)> {
    fs::create_dir_all(dir)?;
    let guard = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("bridge-identity.lock"))?;
    guard.lock()?;
    let cert_path = dir.join(CERT);
    let key_path = dir.join(KEY);
    match (present(&cert_path)?, present(&key_path)?) {
        (true, true) => {
            restrict_key(&key_path)?;
            let cert = fs::read(cert_path)?;
            let key = fs::read(key_path)?;
            if cert.is_empty() || key.is_empty() {
                return Err(io::Error::other(
                    "Bridge identity is empty. Restore the certificate and key from backup.",
                ));
            }
            Ok((cert, key))
        }
        (false, false) => {
            let identity = rcgen::generate_simple_self_signed(vec!["acrux-bridge".into()])
                .map_err(io::Error::other)?;
            let cert = identity.cert.der().to_vec();
            let key = identity.signing_key.serialize_der();
            let cert_file = stage(dir, &cert, false)?;
            let key_file = stage(dir, &key, true)?;
            key_file.persist_noclobber(&key_path)?;
            cert_file.persist_noclobber(&cert_path)?;
            #[cfg(unix)]
            fs::File::open(dir)?.sync_all()?;
            Ok((cert, key))
        }
        _ => Err(io::Error::other(
            "Incomplete bridge identity. Restore the matching certificate and key from backup.",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_starts_and_restart_keep_the_identity() {
        let dir = tempfile::tempdir().unwrap();
        std::thread::scope(|s| {
            let first = s.spawn(|| load_or_generate(dir.path()).unwrap());
            let second = load_or_generate(dir.path()).unwrap();
            assert!(first.join().unwrap() == second);
            assert!(load_or_generate(dir.path()).unwrap() == second);
        });
    }

    #[test]
    fn partial_identity_is_preserved_in_both_directions() {
        for (existing, missing) in [(CERT, KEY), (KEY, CERT)] {
            let dir = tempfile::tempdir().unwrap();
            fs::write(dir.path().join(existing), b"original").unwrap();
            assert!(load_or_generate(dir.path()).is_err());
            assert_eq!(fs::read(dir.path().join(existing)).unwrap(), b"original");
            assert!(!dir.path().join(missing).exists());
        }
    }

    #[test]
    fn invalid_storage_returns_an_error() {
        let file = tempfile::NamedTempFile::new().unwrap();
        assert!(load_or_generate(file.path()).is_err());
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(CERT), []).unwrap();
        fs::write(dir.path().join(KEY), []).unwrap();
        assert!(load_or_generate(dir.path()).is_err());
        assert_eq!(fs::metadata(dir.path().join(KEY)).unwrap().len(), 0);
    }
}
