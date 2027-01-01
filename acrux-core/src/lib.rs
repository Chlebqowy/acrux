//! Shared chat visibility. One atomic record per native agent session.
use serde::{Deserialize, Serialize};
use std::{fs, io, path::PathBuf};
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Rule {
    Public,
    Hidden,
    Whitelist(Vec<String>),
    Blacklist(Vec<String>),
}
impl Rule {
    pub fn allows(&self, app: &str) -> bool {
        match self {
            Self::Public => true,
            Self::Hidden => false,
            Self::Whitelist(v) => v.iter().any(|a| a == app),
            Self::Blacklist(v) => !v.iter().any(|a| a == app),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Chat {
    pub key: String,
    pub origin: String,
    pub title: String,
    pub rule: Rule,
}
pub fn directory() -> io::Result<PathBuf> {
    std::env::var_os("ACRUX_CHAT_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|p| p.join(".acrux/chats")))
        .ok_or_else(|| io::Error::other("missing home"))
}
fn file(key: &str) -> io::Result<PathBuf> {
    let name: String = key.bytes().map(|b| format!("{b:02x}")).collect();
    Ok(directory()?.join(format!("{name}.json")))
}
pub fn read(key: &str) -> io::Result<Option<Chat>> {
    match fs::read(file(key)?) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
pub fn visible(key: &str, app: &str) -> bool {
    read(key).is_ok_and(|c| c.is_none_or(|c| c.rule.allows(app)))
}
impl Chat {
    pub fn save(&self, replace: bool) -> io::Result<()> {
        use std::io::Write;
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let path = file(&self.key)?;
        fs::create_dir_all(directory()?)?;
        let tmp = path.with_extension(format!(
            "{}.{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let mut f = fs::File::create_new(&tmp)?;
        let result = (|| {
            f.write_all(&serde_json::to_vec(self)?)?;
            drop(f);
            if replace {
                fs::rename(&tmp, &path)
            } else {
                match fs::File::create_new(&path) {
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
                    Ok(mut dest) => dest.write_all(&serde_json::to_vec(self)?),
                    Err(e) => Err(e),
                }
            }
        })();
        let _ = fs::remove_file(tmp);
        result
    }
}
pub fn register(key: &str, origin: &str, title: &str) -> io::Result<()> {
    if key.ends_with(':') || read(key)?.is_some() {
        return Ok(());
    }
    let rule = read(&format!("@{origin}"))?.map(|c| c.rule).unwrap_or_else(|| {
        if origin.starts_with("game.") {
            Rule::Whitelist(vec![origin.into()])
        } else {
            Rule::Public
        }
    });
    Chat { key: key.into(), origin: origin.into(), title: title.into(), rule }.save(false)
}
#[test]
fn rules() {
    let apps = vec!["game.chess".into()];
    for (rule, expected) in [
        (Rule::Public, [true, true]),
        (Rule::Hidden, [false, false]),
        (Rule::Whitelist(apps.clone()), [true, false]),
        (Rule::Blacklist(apps), [false, true]),
    ] {
        assert_eq!(["game.chess", "naron"].map(|a| rule.allows(a)), expected);
        assert_eq!(
            serde_json::from_str::<Rule>(&serde_json::to_string(&rule).unwrap()).unwrap(),
            rule
        );
    }
}
