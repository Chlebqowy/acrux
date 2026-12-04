//! `orbit://pair?url=…&token=…&fingerprint=…&invite=…&kind=…&label=…` (mobile's `settings.rs`).

/// A parsed pairing link or `<url> [token]` line. Empty fields were not given.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PairLink {
    pub url: String,
    pub token: String,
    pub label: String,
    pub fingerprint: String,
    /// A one-time invitation that still has to be confirmed (only Orbit's phone app does that).
    pub invite: String,
}

/// An http(s) URL with a host, and nothing a command line would split.
pub fn full_url(url: &str) -> bool {
    let url = url.trim().to_ascii_lowercase();
    !url.contains(char::is_whitespace) && ["http://", "https://"].iter().any(|p| url.starts_with(p) && url.len() > p.len())
}

pub fn parse(text: &str) -> Option<PairLink> {
    let text = text.trim();
    let mut link = PairLink::default();
    if let Some(query) = text.strip_prefix("orbit://pair?") {
        for (key, value) in query.split('&').filter_map(|kv| kv.split_once('=')) {
            let value = decode(value);
            match key {
                "url" => link.url = value,
                "token" => link.token = value,
                "label" => link.label = value,
                "fingerprint" => link.fingerprint = value,
                "invite" => link.invite = value,
                _ => {}
            }
        }
    } else {
        let mut parts = text.split_whitespace();
        link.url = parts.next().unwrap_or_default().to_owned();
        link.token = parts.next().unwrap_or_default().to_owned();
    }
    full_url(&link.url).then_some(link)
}

/// The invitation Orbit imports to pair with this computer.
pub fn invitation(url: &str, invite: &str, fingerprint: &str, label: &str) -> String {
    format!(
        "orbit://pair?url={}&invite={invite}&fingerprint={fingerprint}&kind=pc&label={}",
        encode(url),
        encode(label)
    )
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => char::from(b).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%').then(|| s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(hex.unwrap_or(bytes[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_and_lines_parse() {
        let p = parse("orbit://pair?url=http%3A%2F%2F10.0.0.2%3A8787&token=a%20b&label=Work").unwrap();
        assert_eq!((p.url.as_str(), p.token.as_str(), p.label.as_str()), ("http://10.0.0.2:8787", "a b", "Work"));
        assert_eq!(parse("http://pc:1 tok").unwrap().token, "tok");
        assert!(parse("nonsense").is_none());
        let back = parse(&invitation("https://10.0.0.2:8787", "ab", "cd", "My PC")).unwrap();
        assert_eq!((back.url.as_str(), back.invite.as_str()), ("https://10.0.0.2:8787", "ab"));
        assert_eq!((back.fingerprint.as_str(), back.label.as_str()), ("cd", "My PC"));
    }
}
