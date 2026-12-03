//! What Settings does outside the sheet: starting the draft, saving it, and the buttons that
//! act (terminals, bridges, sync, links).

use std::sync::{Arc, Mutex};

use egui::Context;

use super::form::{Form, pairing_link};
use crate::orbit::backend::BackendKind;
use crate::orbit::config::{AppConfig, ThemeMode};
use crate::orbit::core::Cmd;
use crate::orbit::state::AppState;
use crate::orbit::theme::{Theme, save_custom_colours};
use crate::orbit::{cloud, sync};
use crate::ui::{Acrux, system};

/// A button that acts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ask {
    Install(BackendKind),
    SignIn(BackendKind),
    CheckAgents,
    Connect { url: String, token: String },
    Disconnect,
    ToggleShare,
    CopyPairing,
    OpenUrl(String),
    CopyFolder,
    CloudSync,
    CloudStatus,
    ConfigSync,
    ConfigStatus,
}

/// The last sync's output, shared with the thread that runs it.
pub type Report = Arc<Mutex<String>>;

pub fn read(report: &Report) -> String {
    report.lock().map(|r| r.clone()).unwrap_or_default()
}

/// A fresh draft from what is saved now (agents' commands change the file too).
pub fn draft(acrux: &mut Acrux, state: Option<&AppState>) -> Form {
    if acrux.demo.is_none() {
        let theme = acrux.config.theme_mode;
        acrux.config = AppConfig::load();
        acrux.config.theme_mode = theme;
    }
    let model = state.map_or("", |s| s.current_model.as_str());
    Form::new(&acrux.config, &acrux.prefs, model, Theme::load(ThemeMode::Custom).custom_colours())
}

/// Applies and saves the draft. `false`: the custom colours couldn't be written.
pub fn save(acrux: &mut Acrux, form: &Form) -> bool {
    form.apply(&mut acrux.config, &mut acrux.prefs);
    acrux.apply_config();
    if form.palette != form.palette_was && acrux.demo.is_none() {
        if let Err(e) = save_custom_colours(&form.palette) {
            acrux.menus.form.error = e;
            return false;
        }
        if acrux.theme.mode == ThemeMode::Custom {
            acrux.theme = Theme::load(ThemeMode::Custom);
        }
    }
    acrux.menus.form.error.clear();
    acrux.set_toast("Settings saved");
    true
}

/// Runs a button action; returns whether Settings should close.
pub fn perform(ctx: &Context, acrux: &mut Acrux, form: &Form, ask: Ask) -> bool {
    // Demo runs (screenshots, tests) never touch the machine.
    let demo = acrux.demo.is_some();
    match ask {
        Ask::Install(kind) => terminal(acrux, system::install_command(kind)),
        Ask::SignIn(kind) => terminal(acrux, system::sign_in_command(kind)),
        Ask::CheckAgents => {
            acrux.send(Cmd::DetectAgents);
            acrux.set_toast("Checking the agents again");
        }
        Ask::Connect { url, token } => {
            form.apply(&mut acrux.config, &mut acrux.prefs);
            acrux.apply_config();
            acrux.send(Cmd::Connect { url, token });
            return true;
        }
        Ask::Disconnect => {
            acrux.send(Cmd::Submit("/reconnect".to_owned()));
            acrux.set_toast("Reconnecting to this computer's agent");
        }
        Ask::ToggleShare => acrux.send(Cmd::ToggleRemote),
        Ask::CopyPairing => {
            if let Some(s) = acrux.active_state()
                && let Some(url) = &s.remote_url
            {
                ctx.copy_text(pairing_link(url, &s.remote_token));
                acrux.set_toast("Copied the pairing link");
            }
        }
        Ask::OpenUrl(url) => ctx.open_url(egui::OpenUrl::new_tab(url)),
        Ask::CopyFolder => {
            if let Some(dir) = crate::config_dir() {
                ctx.copy_text(dir.display().to_string());
                acrux.set_toast("Copied the settings folder's path");
            }
        }
        Ask::CloudStatus => {
            let repo = if form.cloud_repo.trim().is_empty() { "(not set)" } else { form.cloud_repo.trim() };
            let count = cloud::list_conversations().len();
            let text = format!("Repository: {repo}\nBranch: {}\nSaved conversations: {count}", form.cloud_branch);
            set(&acrux.menus.form.report, text);
        }
        Ask::CloudSync | Ask::ConfigSync | Ask::ConfigStatus if demo => {
            acrux.set_toast("Not in the demo");
        }
        Ask::CloudSync => {
            let (repo, branch) = (form.cloud_repo.clone(), form.cloud_branch.clone());
            background(ctx, acrux, "Syncing conversations…", move || cloud::sync_cloud_repo(&repo, &branch));
        }
        Ask::ConfigSync => {
            let mut config = acrux.config.clone();
            let mut prefs = acrux.prefs.clone();
            form.apply(&mut config, &mut prefs);
            // This run is the configs only, whatever auto-sync says.
            config.auto_sync_cloud = false;
            config.auto_sync_agent_setup = true;
            background(ctx, acrux, "Syncing configs…", move || {
                let report = sync::sync_all(&config);
                (report.ok, format!("{}\n{}", report.summary, report.details))
            });
        }
        Ask::ConfigStatus => background(ctx, acrux, "Reading the config repositories…", || (true, config_status())),
    }
    false
}

fn terminal(acrux: &mut Acrux, command: Option<&str>) {
    let Some(command) = command else { return };
    if acrux.demo.is_some() {
        acrux.set_toast(format!("Not in the demo: {command}"));
        return;
    }
    match system::run_in_terminal(command) {
        Ok(()) => acrux.set_toast("Opened a terminal. Press \"Check again\" when it is done"),
        Err(e) => acrux.set_toast(format!("Run `{command}` yourself: {e}")),
    }
}

fn set(report: &Report, text: String) {
    if let Ok(mut r) = report.lock() {
        *r = text;
    }
}

/// Runs a Git job off the UI thread; its output lands in "Last result" and a toast.
fn background(ctx: &Context, acrux: &mut Acrux, doing: &str, job: impl FnOnce() -> (bool, String) + Send + 'static) {
    set(&acrux.menus.form.report, doing.to_owned());
    let (report, toast, ctx) = (acrux.menus.form.report.clone(), acrux.toast_tx.clone(), ctx.clone());
    std::thread::spawn(move || {
        let (ok, text) = job();
        set(&report, text);
        let _ = toast.send(if ok { "Done" } else { "Failed: see Settings > Sync" }.to_owned());
        ctx.request_repaint();
    });
}

/// `git status` of the two agent config folders.
fn config_status() -> String {
    let Some(home) = dirs::home_dir() else { return "No home folder".to_owned() };
    [".claude", ".gemini"]
        .map(|name| {
            let dir = home.join(name);
            if !dir.join(".git").exists() {
                return format!("~/{name}: not a Git repository");
            }
            let out = std::process::Command::new("git").arg("-C").arg(&dir).args(["status", "-sb"]).output();
            match out {
                Ok(out) => {
                    let text = String::from_utf8_lossy(&out.stdout);
                    let head = text.lines().next().unwrap_or("?");
                    format!("~/{name}: {head}, {} changed", text.lines().count().saturating_sub(1))
                }
                Err(e) => format!("~/{name}: {e}"),
            }
        })
        .join("\n")
}
