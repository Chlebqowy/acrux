use super::*;
use crate::orbit::{
    backend::{BackendKind, ResumeMode},
    config::AppConfig,
    core::{self, Cmd, TabSpec},
};
use std::sync::OnceLock;

pub(crate) static PAIR_RESULT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static WORKER: OnceLock<()> = OnceLock::new();

pub fn inside() -> bool {
    WORKER.get().is_some()
}

/// Private entry point. An environment variable or hidden CLI flag alone must
/// never switch a normal desktop instance back to in-process hosting.
pub fn worker(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<()> {
    let status = std::fs::read_to_string("/proc/self/status")?;
    anyhow::ensure!(
        std::process::id() == 2
            && std::env::current_exe()? == std::path::Path::new("/acrux-worker")
            && std::fs::read_to_string("/proc/1/comm")?.trim() == "bwrap"
            && status.lines().any(|line| line == "NoNewPrivs:\t1")
            && status.lines().any(|line| line == "CapEff:\t0000000000000000")
            && std::env::var("HOME").as_deref() == Ok("/home/remote")
            && std::env::var_os("DISPLAY").is_none(),
        "Missing isolation"
    );
    let backend =
        args.next().and_then(|a| BackendKind::parse(a.to_str()?)).context("Missing backend")?;
    let port = args.next().and_then(|a| a.to_str()?.parse().ok()).context("Missing port")?;
    WORKER.set(()).map_err(|()| anyhow::anyhow!("Already running"))?;
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?
        .block_on(serve(backend, port))
}

async fn serve(backend: BackendKind, port: u16) -> Result<()> {
    let rt = tokio::runtime::Handle::current();
    let config = AppConfig::load();
    let (toasts, _) = mpsc::unbounded_channel();
    let wake = Arc::new(tokio::sync::Notify::new());
    let signal = wake.clone();
    let mut globals =
        core::start_globals(&rt, &config, Arc::new(move || signal.notify_one()), toasts);
    globals.bins.remote_port = port;
    std::fs::create_dir_all("/home/remote/workspace")?;
    let tab = core::spawn_tab(
        &rt,
        TabSpec {
            backend,
            cwd: "/home/remote/workspace".into(),
            resume: ResumeMode::Fresh,
            demo: None,
        },
        config,
        globals,
    );
    tab.send(Cmd::ToggleRemote);
    let mut input = tokio::io::stdin();
    let mut previous = None;
    loop {
        tokio::select! {
            result = input.read_u8() => match result? {
                decision @ (b'y' | b'n') => {
                    let mut code = [0; 6];
                    input.read_exact(&mut code).await?;
                    if tab.state().remote_pair_code.as_ref().is_some_and(|s| s.as_bytes() == code) {
                        tab.send(Cmd::PairDecision(decision == b'y'));
                    }
                }
                b'f' => devices::forget_all(std::path::Path::new("/pairing")).map_err(anyhow::Error::msg)?,
                _ => break,
            },
            () = wake.notified() => {
                let state = tab.state();
                if let Some(link) = &state.remote_link {
                    let (peer, invite) = peers::parse_pairing(link).context("Invalid link")?;
                    let update = Status {
                        fingerprint: peer.fingerprint.context("Missing fingerprint")?,
                        invite: invite.context("Missing invitation")?,
                        code: state.remote_pair_code.clone(),
                        clients: state.remote_clients,
                        linked: PAIR_RESULT.load(Ordering::Relaxed),
                    };
                    if previous.as_ref() != Some(&update) {
                        println!("{}",serde_json::to_string(&update)?);
                        previous=Some(update);
                    }
                } else if previous.is_some() {
                    break;
                }
            }
        }
    }
    Ok(())
}
