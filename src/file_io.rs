//! Bounded editor reads and same-directory replacement. A revision describes the bytes
//! actually read, before line ending normalization, and the file they came from.
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
    sync::Mutex,
};

fn revision(meta: &fs::Metadata, data: &[u8]) -> String {
    use base64::Engine;
    use ring::digest::{SHA256, digest};
    let hash = base64::engine::general_purpose::STANDARD.encode(digest(&SHA256, data));
    #[cfg(unix)]
    let identity = {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino())
    };
    #[cfg(not(unix))]
    let identity = meta.created().ok();
    format!("{identity:?}/{:?}/{hash}", meta.modified().ok())
}

pub(crate) fn read(path: &Path, max: u64) -> io::Result<(Vec<u8>, String)> {
    let check = |meta: &fs::Metadata| {
        if !meta.is_file() || meta.len() > max {
            return Err(io::Error::other(format!(
                "Expected a regular file up to {} KB",
                max / 1024
            )));
        }
        Ok(())
    };
    check(&fs::metadata(path)?)?;
    let file = fs::File::open(path)?;
    let meta = file.metadata()?;
    check(&meta)?;
    let mut data = Vec::new();
    file.take(max + 1).read_to_end(&mut data)?;
    if data.len() as u64 != meta.len() {
        return Err(io::Error::other("File changed during read"));
    }
    let version = revision(&meta, &data);
    Ok((data, version))
}

pub(crate) enum Expected<'a> {
    New,
    Revision(&'a str),
    // Settings files and older peers without a read revision.
    Any,
}

pub(crate) fn save(path: &Path, data: &[u8], expected: Expected<'_>) -> io::Result<String> {
    stage(path, expected, |file| file.write_all(data), data)
}

fn stage(
    path: &Path,
    expected: Expected<'_>,
    write: impl FnOnce(&mut fs::File) -> io::Result<()>,
    data: &[u8],
) -> io::Result<String> {
    // Follow an existing symlink to its target. Never replace a dangling link.
    let target = match fs::symlink_metadata(path) {
        Ok(_) => path.canonicalize()?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => path.to_owned(),
        Err(e) => return Err(e),
    };
    let mut tmp = tempfile::NamedTempFile::new_in(target.parent().unwrap_or(Path::new(".")))?;
    write(tmp.as_file_mut())?;
    tmp.as_file().sync_all()?;
    // Serialize competing editors and hosted writes at the compare-and-replace boundary.
    static COMMIT: Mutex<()> = Mutex::new(());
    let _guard = COMMIT.lock().unwrap_or_else(|e| e.into_inner());
    let conflict =
        || io::Error::other("File changed or already exists. Reload or save to a new path.");
    let meta = match fs::metadata(&target) {
        Ok(m) => Some(m),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    if let Expected::Revision(version) = expected
        && (meta.is_none() || read(&target, 4 * 1024 * 1024)?.1 != version)
    {
        return Err(conflict());
    }
    let file = if let Some(meta) = meta {
        if matches!(expected, Expected::New) {
            return Err(conflict());
        }
        if !meta.is_file() || meta.permissions().readonly() {
            return Err(io::Error::other("Destination must be a writable regular file"));
        }
        #[cfg(unix)]
        if std::os::unix::fs::MetadataExt::nlink(&meta) > 1 {
            return Err(io::Error::other("Multiple hard links. Save to a new path."));
        }
        tmp.as_file().set_permissions(meta.permissions())?;
        tmp.persist(&target).map_err(|e| e.error)?
    } else {
        tmp.persist_noclobber(&target).map_err(|e| e.error)?
    };
    drop(file);
    Ok(revision(&fs::metadata(target)?, data))
}

/// A settings file may contain tokens. Keep the staging file's private permissions and
/// reject malformed existing files instead of replacing them with defaults.
pub(crate) fn write_settings<T: serde::de::DeserializeOwned>(
    path: &Path,
    text: &str,
) -> Result<(), String> {
    let save = || -> io::Result<()> {
        let target = if path.is_symlink() { path.canonicalize()? } else { path.to_owned() };
        match fs::read_to_string(&target) {
            Ok(original) => {
                toml::from_str::<T>(&original).map_err(|_| {
                    io::Error::other("Invalid existing settings. Repair the file before saving.")
                })?;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let dir = target.parent().ok_or_else(|| io::Error::other("Missing settings directory"))?;
        fs::create_dir_all(dir)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(text.as_bytes())?;
        temp.as_file().sync_all()?;
        temp.persist(target)?;
        Ok(())
    };
    save().map_err(|e| format!("Could not save {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_write_and_conflicts_preserve_disk_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test");
        let v = save(&path, b"original", Expected::New).unwrap();
        let error = stage(
            &path,
            Expected::Revision(&v),
            |f| {
                f.write_all(b"some")?;
                Err(io::Error::other("disk full"))
            },
            b"some new text",
        );
        assert!(error.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"original");
        save(&path, b"external", Expected::Revision(&v)).unwrap();
        assert!(save(&path, b"stale", Expected::Revision(&v)).is_err());
        assert!(save(&path, b"stale", Expected::New).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"external");
        fs::remove_file(&path).unwrap();
        assert!(save(&path, b"stale", Expected::Revision(&v)).is_err());
        assert!(!path.exists());
    }
}
