//! Linking computers, shared by Acrux and Meissa: the saved peers, the pairing links they come
//! from and this computer's request to be let in by another one.

use serde::{Deserialize, Serialize};

use super::pair::{PairClient, PairEvent};

/// What whoever holds the link can do; Orbit shows the same words.
#[cfg(target_os = "linux")]
pub const PAIRING_WARNING: &str = "Phones control a separate Linux workspace with its own files and agent sign-ins. Pair again for this workspace. Keep the link private. Screen control is unavailable while sharing.";

#[cfg(not(target_os = "linux"))]
pub const PAIRING_WARNING: &str = "A paired device gets full control of this computer: it can run commands, read and \
    change files and use your signed-in agents. Pair only your own devices and keep the link private.";

/// A machine running Orbit's bridge (mobile's `BridgeTarget`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Peer {
    pub name: String,
    pub url: String,
    pub token: String,
    pub fingerprint: Option<String>,
    pub default_workspace: String,
    pub hide_url: bool,
    /// "This computer" can be edited but not renamed or removed.
    pub builtin: bool,
}

/// The saved peers with "This computer" first when it isn't stored yet.
pub fn with_builtin(mut peers: Vec<Peer>) -> Vec<Peer> {
    if !peers.iter().any(|p| p.builtin) {
        let url = "http://127.0.0.1:8787".into();
        peers.insert(0, Peer { name: "This computer".into(), url, builtin: true, ..Peer::default() });
    }
    peers
}

/// Adds a freshly paired peer and returns its index. Pairing again with a known address renews
/// that peer.
pub fn add_paired(peers: &mut Vec<Peer>, peer: Peer) -> usize {
    match peers.iter().position(|known| known.url == peer.url && !known.builtin) {
        Some(index) => {
            peers[index].token = peer.token;
            peers[index].fingerprint = peer.fingerprint;
            index
        }
        None => {
            peers.push(peer);
            peers.len() - 1
        }
    }
}

/// Acrux and Meissa both write the saved peers: `ours` plus what `theirs` changed since `base`.
/// Our own edits and removals win; a peer they added, changed or removed is kept that way.
pub fn merge(base: &[Peer], ours: &[Peer], theirs: &[Peer]) -> Vec<Peer> {
    let find = |list: &[Peer], peer: &Peer| {
        list.iter().find(|p| p.builtin == peer.builtin && (peer.builtin || p.url == peer.url)).cloned()
    };
    let mut merged: Vec<Peer> = ours
        .iter()
        .filter_map(|peer| match find(base, peer) {
            Some(was) if was == *peer => find(theirs, peer),
            _ => Some(peer.clone()),
        })
        .collect();
    let added = theirs.iter().filter(|p| find(base, p).is_none() && find(ours, p).is_none());
    merged.extend(added.cloned());
    merged
}

/// This computer's request to be let in by another one.
pub struct Joining {
    client: PairClient,
    peer: Peer,
    pub code: Option<String>,
    pub confirmed: bool,
}

/// How a [`Joining`] ended.
pub enum Joined {
    /// The peer, now with its own token.
    Linked(Peer),
    Failed(String),
}

impl std::fmt::Debug for Joining {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Joining").field("peer", &self.peer.name).finish_non_exhaustive()
    }
}

impl Joining {
    /// `wake` is called when there is news to [`Joining::poll`].
    pub fn start(peer: Peer, invite: &str, wake: impl Fn() + Send + 'static) -> Result<Self, String> {
        let fingerprint = peer.fingerprint.as_deref().unwrap_or_default();
        let client = PairClient::start(&peer.url, invite, fingerprint, wake)?;
        Ok(Self { client, peer, code: None, confirmed: false })
    }

    pub fn name(&self) -> &str {
        &self.peer.name
    }

    /// The person here compared the codes.
    pub fn confirm(&mut self) {
        if self.code.is_some() && !self.confirmed {
            self.client.confirm();
            self.confirmed = true;
        }
    }

    /// Takes in what the other computer said; `Some` once the request is over.
    pub fn poll(&mut self) -> Option<Joined> {
        let mut over = None;
        for event in self.client.poll() {
            match event {
                PairEvent::Code(code) => self.code = Some(code),
                PairEvent::Linked(token) => over = Some(Joined::Linked(Peer { token, ..self.peer.clone() })),
                PairEvent::Error(problem) => over = Some(Joined::Failed(problem)),
            }
        }
        over
    }
}

/// An http(s) URL with a host, and nothing a command line would split.
pub fn full_url(url: &str) -> bool {
    let url = url.trim().to_ascii_lowercase();
    !url.contains(char::is_whitespace) && ["http://", "https://"].iter().any(|p| url.starts_with(p) && url.len() > p.len())
}

/// `orbit://pair?url=…&token=…&label=…` (or `naron://`) or a `<url> <token>` line (mobile's `parse_pairing`).
/// The second value is the invitation of a link that still has to be confirmed on both sides.
pub fn parse_pairing(text: &str) -> Option<(Peer, Option<String>)> {
    let text = text.trim();
    let mut peer = Peer::default();
    let mut invite = None;
    // `naron://` links come from installed Naron versions; the scheme is case-insensitive.
    let query = ["orbit://pair?", "naron://pair?"].iter().find_map(|scheme| {
        text.get(..scheme.len()).filter(|head| head.eq_ignore_ascii_case(scheme)).map(|_| &text[scheme.len()..])
    });
    if let Some(query) = query {
        for (key, value) in query.split('&').filter_map(|kv| kv.split_once('=')) {
            let value = percent_decode(value);
            match key {
                "url" => peer.url = value,
                "token" => peer.token = value,
                "fingerprint" => peer.fingerprint = Some(value),
                "label" => peer.name = value,
                "invite" => invite = Some(value),
                _ => {}
            }
        }
    } else {
        let mut parts = text.split_whitespace();
        peer.url = parts.next().unwrap_or_default().to_owned();
        peer.token = parts.next().unwrap_or_default().to_owned();
    }
    full_url(&peer.url).then_some((peer, invite))
}

fn percent_decode(s: &str) -> String {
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
