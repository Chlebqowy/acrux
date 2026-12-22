//! The desktop never parses bridge requests. Only bounded pairing state
//! crosses stdout. stdin carries local decisions, never agent prompts.
use super::*;
use std::path::PathBuf;
mod launch;
mod worker;
pub(crate) use worker::PAIR_RESULT;
pub use worker::{inside, worker};

#[derive(serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Status {
    fingerprint: String,
    invite: String,
    code: Option<String>,
    clients: usize,
    linked: bool,
}

impl Status {
    fn link(&self, url: &str) -> String {
        invitation_link(url, &self.invite, &self.fingerprint, "Acrux isolated")
    }
}

async fn read_status(reader: &mut (impl AsyncBufReadExt + Unpin)) -> Result<Status> {
    let mut buf = Vec::new();
    let count = reader.take(512).read_until(b'\n', &mut buf).await?;
    anyhow::ensure!(
        count > 0 && count < 512 && buf.last() == Some(&b'\n'),
        "Missing worker status"
    );
    let status: Status = serde_json::from_slice(&buf)?;
    let hex = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
    anyhow::ensure!(
        hex(&status.invite)
            && hex(&status.fingerprint)
            && status.clients <= MAX_CONNECTIONS
            && status
                .code
                .as_ref()
                .is_none_or(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_digit())),
        "Invalid worker status"
    );
    Ok(status)
}

pub(super) struct Controller {
    pub link: String,
    decisions: mpsc::Sender<u8>,
    task: JoinHandle<()>,
}
impl Controller {
    pub fn decide(&self, accept: bool) {
        let _ = self.decisions.try_send(if accept { b'y' } else { b'n' });
    }
    pub async fn stop(self) {
        drop(self.decisions);
        let _ = self.task.await;
    }
}

fn data() -> Result<PathBuf> {
    Ok(crate::state_dir().context("No state directory")?.join("isolated"))
}

pub(crate) fn claude() -> Result<(std::process::Command, std::os::unix::net::UnixListener)> {
    let lock = desktop_lock::acquire()?;
    let base = data()?;
    let mut cmd = launch::command(None, &base.join("home"), &base.join("pairing"))?;
    cmd.args([
        "/bin/bash",
        "-c",
        "mkdir -p workspace && cd workspace && exec claude remote-control",
    ]);
    Ok((cmd, lock))
}

pub(crate) fn forget() -> Result<(), String> {
    let dir = data().map_err(|e| e.to_string())?.join("pairing");
    devices::forget_all(&dir)
}

pub(super) async fn launch(
    port: u16,
    backend: &str,
    events: mpsc::UnboundedSender<RemoteEvent>,
) -> Result<RemoteServer> {
    let guard = desktop_lock::acquire()?;
    let base = data()?;
    start(port, backend, events, guard, base).await
}

async fn start(
    port: u16,
    backend: &str,
    events: mpsc::UnboundedSender<RemoteEvent>,
    guard: std::os::unix::net::UnixListener,
    base: PathBuf,
) -> Result<RemoteServer> {
    let pairing = base.join("pairing");
    let mut revoked = devices::revocations();
    let mut child =
        tokio::process::Command::from(launch::command(Some(port), &base.join("home"), &pairing)?)
            .args(["/acrux-worker", "--isolated-bridge", backend, &port.to_string()])
            .kill_on_drop(true)
            .spawn()
            .context("Cannot start isolated sharing (requires bubblewrap and pasta)")?;
    let mut reader = BufReader::new(child.stdout.take().context("Missing status pipe")?);
    let mut stdin = child.stdin.take().context("Missing decision pipe")?;
    let mut last = tokio::time::timeout(Duration::from_secs(15), read_status(&mut reader))
        .await
        .context("Isolated bridge startup timed out")?
        .context("Isolated bridge unavailable. Check bubblewrap, pasta and network access.")?;
    let id = NEXT_SERVER_ID.fetch_add(1, Ordering::Relaxed);
    let sender = RemoteSender { server_id: id, events };
    let client_count = Arc::new(AtomicUsize::new(0));
    let url = format!("https://{}:{port}", detect_lan_ip().unwrap_or_else(|| "127.0.0.1".into()));
    let lan_url = url.clone();
    let fingerprint = last.fingerprint.clone();
    let link = last.link(&url);
    let count = client_count.clone();
    let (decisions, mut rx) = mpsc::channel::<u8>(1);
    let task = tokio::spawn(async move {
        let _guard = guard;
        'listen: loop {
            let read = read_status(&mut reader);
            tokio::pin!(read);
            let next = loop {
                tokio::select! {
                    biased;
                    decision = rx.recv() => {
                        let Some(byte) = decision else { break 'listen };
                        if let Some(code) = &last.code {
                            let mut message = vec![byte];
                            message.extend(code.as_bytes());
                            if stdin.write_all(&message).await.is_err() { break 'listen }
                        }
                    }
                    () = revoked.next(&pairing) => if stdin.write_all(b"f").await.is_err() { break 'listen },
                    result = &mut read => match result {
                        Ok(next) if next.fingerprint == last.fingerprint => break next,
                        _ => break 'listen,
                    }
                }
            };
            if next.clients != last.clients {
                count.store(next.clients, Ordering::Relaxed);
                sender.send(RemoteCommand::ClientCountChanged(next.clients));
            }
            if next.invite != last.invite {
                sender
                    .send(RemoteCommand::PairEnded { linked: next.linked, link: next.link(&url) });
            }
            if next.code != last.code
                && let Some(code) = next.code.clone()
            {
                sender.send(RemoteCommand::PairRequest { code });
            }
            last = next;
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        let _ = child.kill().await;
        // Waiting for the outer bwrap alone can race the kernel tearing down
        // its PID namespace. Drain the pipe until the last writer is gone.
        let _ = tokio::io::copy(&mut reader, &mut tokio::io::sink()).await;
        // Allow the TCP forwarder to release its socket before enabling
        // screen control or accepting a new sharing request.
        for _ in 0..100 {
            if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        sender.send(RemoteCommand::SandboxStopped);
    });
    Ok(RemoteServer {
        id,
        bind_addr: format!("0.0.0.0:{port}"),
        lan_url,
        port,
        fingerprint,
        client_count,
        local: None,
        sandbox: Some(Controller { link, decisions, task }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn only_bounded_pair_status_is_allowed() {
        let mut valid = json!({"invite":"a".repeat(64),"fingerprint":"0".repeat(64),
            "code":"120340","clients":2,"linked":false});
        let line = |v: &Value| format!("{v}\n");
        assert!(read_status(&mut line(&valid).as_bytes()).await.is_ok());
        for (field, value) in [
            ("clients", json!(999)),
            ("code", json!("abcdef")),
            ("invite", json!("bad")),
            ("command", json!("prompt")),
            ("fingerprint", json!("b".repeat(600))),
        ] {
            let original = valid.clone();
            valid[field] = value;
            assert!(read_status(&mut line(&valid).as_bytes()).await.is_err());
            valid = original;
        }
    }

    #[test]
    #[ignore = "requires cargo build, bubblewrap, pasta and network namespaces"]
    fn isolated_environment() {
        let dir = tempfile::tempdir().unwrap();
        let mut cmd =
            launch::command(None, &dir.path().join("home"), &dir.path().join("pairing")).unwrap();
        let status = cmd.args(["/bin/bash", "-c", r#"
          test "$HOME" = /home/remote && test -z "$DISPLAY$WAYLAND_DISPLAY$DBUS_SESSION_BUS_ADDRESS" &&
          test ! -e /run/user && test ! -e /tmp/.X11-unix && test ! -e /dev/net/tun &&
          test ! -e /proc/3/root/home/user && ! /acrux-worker --screen desktop shot
        "#]).status().unwrap();
        assert!(status.success());
    }

    #[tokio::test]
    #[ignore = "requires cargo build, bubblewrap, pasta and network namespaces"]
    async fn isolated_pairing() {
        tokio::time::timeout(Duration::from_secs(30), async {
            let dir = tempfile::tempdir().unwrap();
            let port =
                std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
            let (events, mut rx) = mpsc::unbounded_channel();
            let server = start(
                port,
                "codex",
                events,
                desktop_lock::acquire().unwrap(),
                dir.path().to_owned(),
            )
            .await
            .unwrap();
            assert!(desktop_lock::acquire().is_err());
            assert!(dir.path().join("home/workspace").is_dir());
            let url = format!("https://127.0.0.1:{port}");
            let (_, invite) = peers::parse_pairing(&server.pairing_link()).unwrap();
            let phone =
                PairClient::start(&url, &invite.unwrap(), &server.fingerprint, || {}).unwrap();
            let mut shown = None;
            let token = 'paired: loop {
                for event in phone.poll() {
                    match event {
                        PairEvent::Error(message) => panic!("{message}"),
                        PairEvent::Code(code) => {
                            shown = Some(code);
                            phone.confirm();
                        }
                        PairEvent::Linked(token) => {
                            assert!(devices::knows(&dir.path().join("pairing"), &token));
                            break 'paired token;
                        }
                    }
                }
                if shown.is_some() {
                    if let RemoteCommand::PairRequest { code } = rx.recv().await.unwrap().command {
                        assert_eq!(shown.take().unwrap(), code);
                        server.decide_pairing(true);
                    } else {
                        panic!("missing pairing request")
                    }
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            };
            let (tx, _) = mpsc::unbounded_channel();
            let phone = RemotePhoneClient::connect(&url, &token, Some(&server.fingerprint), tx)
                .await
                .unwrap();
            phone.shutdown();
            server.stop().await;
            assert!(desktop_lock::acquire().is_ok());
            assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
        })
        .await
        .unwrap()
    }
}
