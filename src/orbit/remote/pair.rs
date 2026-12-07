//! Pairing with approval, both sides of Orbit's exchange (`orbit-proto/src/pair.rs`): a one-time
//! invitation opens `/pair?invite=`, the host sends a six-digit code, the joining device sends
//! `confirm`, the person at the host accepts, and only then is a token of its own handed out.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc as events};
use std::time::Duration;

use anyhow::Result;
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt as _;
use tokio::sync::{mpsc, oneshot};

use super::transport::BridgeStream;
use super::{RemoteCommand, RemoteSender, WsFrame, devices, open_ws, read_ws_frame, write_ws_client_text, write_ws_text};

/// Orbit gives up on a request after 100 s.
const PAIRING: Duration = Duration::from_secs(95);

/// The link that invites one device (`orbit://pair?…`).
pub fn invitation_link(url: &str, invite: &str, fingerprint: &str, label: &str) -> String {
    let encode = |s: &str| url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>().replace('+', "%20");
    format!(
        "orbit://pair?url={}&invite={invite}&fingerprint={}&kind=pc&label={}",
        encode(url),
        encode(fingerprint),
        encode(label)
    )
}

#[derive(Default)]
struct Open {
    invite: String,
    /// The device waiting for this computer's answer.
    pending: Option<oneshot::Sender<bool>>,
}

/// The host's side: the current invitation and the request waiting on it.
#[derive(Clone, Default)]
pub(super) struct Invitations(Arc<Mutex<Open>>);

impl Invitations {
    pub fn new() -> Result<Self, String> {
        let open = Open { invite: devices::secret()?, pending: None };
        Ok(Self(Arc::new(Mutex::new(open))))
    }

    fn open(&self) -> MutexGuard<'_, Open> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn current(&self) -> String {
        self.open().invite.clone()
    }

    pub fn accepts(&self, invite: &str) -> bool {
        let current = self.current();
        !current.is_empty() && super::ct_eq(invite, &current)
    }

    /// The person here compared the codes.
    pub fn decide(&self, accept: bool) {
        if let Some(answer) = self.open().pending.take() {
            let _ = answer.send(accept);
        }
    }
}

/// Serves one upgraded `/pair` connection.
pub(super) async fn host(
    mut stream: impl BridgeStream + 'static,
    invitations: &Invitations,
    devices_dir: &Path,
    link: &(dyn Fn(&str) -> String + Send + Sync),
    commands: &RemoteSender,
) -> Result<()> {
    let (answer, decided) = oneshot::channel();
    let busy = {
        let mut open = invitations.open();
        let busy = open.pending.is_some();
        if !busy {
            open.pending = Some(answer);
        }
        busy
    };
    if busy {
        let message = json!({ "type": "pair:error", "message": "Another device is pairing right now." });
        return write_ws_text(&mut stream, &message.to_string()).await;
    }
    let mut random = [0u8; 4];
    getrandom::fill(&mut random).map_err(|error| anyhow::anyhow!("No random numbers: {error}"))?;
    let code = format!("{:06}", u32::from_be_bytes(random) % 1_000_000);
    commands.send(RemoteCommand::PairRequest { code: code.clone() });

    let linked = tokio::time::timeout(PAIRING, exchange(stream, &code, decided, devices_dir))
        .await
        .is_ok_and(|done| done.unwrap_or(false));

    // The invitation is single use, whatever came of it.
    let invite = devices::secret().unwrap_or_default();
    {
        let mut open = invitations.open();
        open.invite.clone_from(&invite);
        open.pending = None;
    }
    commands.send(RemoteCommand::PairEnded { linked, link: link(&invite) });
    Ok(())
}

async fn exchange(
    stream: impl BridgeStream + 'static,
    code: &str,
    mut decided: oneshot::Receiver<bool>,
    devices_dir: &Path,
) -> Result<bool> {
    let (mut reader, mut writer) = tokio::io::split(stream);
    write_ws_text(&mut writer, &json!({ "type": "pair:code", "code": code }).to_string()).await?;
    // A task of its own: reading a frame must not be cancelled half way by the answer arriving.
    let (frames, mut incoming) = mpsc::channel(1);
    let read = tokio::spawn(async move {
        while let Ok(Some(frame)) = read_ws_frame(&mut reader).await {
            if frames.send(frame).await.is_err() {
                break;
            }
        }
    });
    let (mut theirs, mut ours) = (false, false);
    let agreed = loop {
        if theirs && ours {
            break true;
        }
        tokio::select! {
            frame = incoming.recv() => match frame {
                Some(WsFrame::Text(text)) if text == "confirm" => theirs = true,
                Some(WsFrame::Ping(_) | WsFrame::Pong) => {}
                _ => break false,
            },
            decision = &mut decided, if !ours => {
                if !decision.unwrap_or(false) {
                    let message = json!({ "type": "pair:error", "message": "Declined on the computer." });
                    write_ws_text(&mut writer, &message.to_string()).await?;
                    break false;
                }
                ours = true;
            }
        }
    };
    if agreed {
        let token = devices::add(devices_dir).map_err(anyhow::Error::msg)?;
        write_ws_text(&mut writer, &json!({ "type": "pair:linked", "token": token }).to_string()).await?;
    }
    read.abort();
    let _ = writer.shutdown().await;
    Ok(agreed)
}

/// What the joining side hears.
pub enum PairEvent {
    Code(String),
    Linked(String),
    Error(String),
}

/// The joining side, on a thread of its own. Dropping it gives the request up.
pub struct PairClient {
    confirm: mpsc::UnboundedSender<()>,
    events: events::Receiver<PairEvent>,
}

impl PairClient {
    pub fn start(url: &str, invite: &str, fingerprint: &str, wake: impl Fn() + Send + 'static) -> Result<Self, String> {
        let hex64 = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
        if !hex64(invite) || !hex64(fingerprint) || !url.starts_with("https://") {
            return Err("That pairing link is incomplete. Copy it again.".into());
        }
        let (url, path, fingerprint) = (url.to_owned(), format!("/pair?invite={invite}"), fingerprint.to_owned());
        let (confirm, input) = mpsc::unbounded_channel();
        let (output, events) = events::channel();
        std::thread::Builder::new()
            .name("acrux-pair".into())
            .spawn(move || {
                let emit = |event| {
                    let _ = output.send(event);
                    wake();
                };
                let result = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|error| error.to_string())
                    .and_then(|runtime| {
                        runtime.block_on(async {
                            tokio::time::timeout(PAIRING + Duration::from_secs(5), join(&url, &path, &fingerprint, input, &emit))
                                .await
                                .unwrap_or_else(|_| Err(anyhow::anyhow!("The pairing request expired.")))
                                .map_err(|error| format!("{error:#}"))
                        })
                    });
                if let Err(error) = result {
                    emit(PairEvent::Error(error));
                }
            })
            .map_err(|_| "Could not start pairing.")?;
        Ok(Self { confirm, events })
    }

    pub fn confirm(&self) {
        let _ = self.confirm.send(());
    }

    pub fn poll(&self) -> impl Iterator<Item = PairEvent> + '_ {
        self.events.try_iter()
    }
}

async fn join(
    url: &str,
    path: &str,
    fingerprint: &str,
    mut input: mpsc::UnboundedReceiver<()>,
    emit: &impl Fn(PairEvent),
) -> Result<()> {
    let (mut reader, mut writer, _) = open_ws(url, path, "", Some(fingerprint)).await?;
    let (frames, mut incoming) = mpsc::channel(1);
    tokio::spawn(async move {
        while let Ok(Some(frame)) = read_ws_frame(&mut reader).await {
            if frames.send(frame).await.is_err() {
                break;
            }
        }
    });
    loop {
        tokio::select! {
            frame = incoming.recv() => {
                let text = match frame {
                    Some(WsFrame::Text(text)) => text,
                    Some(WsFrame::Ping(_) | WsFrame::Pong) => continue,
                    _ => anyhow::bail!("The computer closed the pairing request."),
                };
                let message: Value = serde_json::from_str(&text)?;
                let value = |key: &str| message[key].as_str().unwrap_or_default().to_owned();
                match message["type"].as_str() {
                    Some("pair:code") => emit(PairEvent::Code(value("code"))),
                    Some("pair:linked") if !value("token").is_empty() => {
                        emit(PairEvent::Linked(value("token")));
                        return Ok(());
                    }
                    Some("pair:error") => anyhow::bail!(value("message")),
                    _ => anyhow::bail!("Unexpected pairing reply."),
                }
            }
            asked = input.recv() => match asked {
                Some(()) => write_ws_client_text(&mut writer, "confirm").await?,
                None => return Ok(()),
            },
        }
    }
}
