//! What Settings does outside the sheet: starting the draft, saving it, and the buttons that
//! act (terminals, bridges, sync, links).

use std::sync::{Arc, Mutex};

use egui::Context;

use super::form::{Form, pairing_link};
use crate::orbit::backend::BackendKind;
use crate::orbit::config::{AppConfig, ThemeMode};
use crate::orbit::config_host;
use crate::orbit::core::Cmd;
use crate::orbit::state::AppState;
use crate::orbit::theme::{Theme, save_custom_colours};
use crate::orbit::sync;
use crate::ui::cloud as shared;
use crate::ui::{Acrux, system};

/// A button that acts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ask {
    Install(BackendKind, bool),
    SignIn(BackendKind),
    ReviewTos(crate::ui::tos::TosSubject),
    CheckAgents,
    Connect { url: String, token: String, workspace: String, fingerprint: Option<String> },
    Disconnect,
    ToggleShare,
    CopyPairing,
    /// Start (`true`) or stop (`false`) hosting Claude Remote Control on this computer.
    RemoteControl(bool),
    CopyRcLink(String),
    OpenUrl(String),
    OpenEventLog,
    CopyFolder,
    Cloud(shared::Job),
    ConfigSync(sync::SetupJob),
    /// Upload (`false`) or download (`true`) Acrux's own config.
    HostConfig(bool),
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
    let custom = Theme::load(ThemeMode::Custom);
    let mut form = Form::new(&acrux.config, &acrux.prefs, model, custom.custom_colours());
    form.schemes = custom.schemes.clone();
    form.schemes_was = custom.schemes;
    form
}

/// Applies and saves the draft. `false`: the custom colours couldn't be written.
pub fn save(acrux: &mut Acrux, form: &Form) -> bool {
    form.apply(&mut acrux.config, &mut acrux.prefs);
    acrux.prefs.shortcuts.clone_from(&form.shortcuts);
    acrux.apply_config();
    if (form.palette != form.palette_was || form.schemes != form.schemes_was) && acrux.demo.is_none() {
        if let Err(e) = save_custom_colours(&form.palette, &form.schemes) {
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
        Ask::Install(kind, update) => {
            if let Some(action) = crate::ui::menus::tos_modal::request_tos_or_run(
                acrux,
                crate::ui::tos::TosSubject::Cli(kind),
                crate::ui::tos::TosAction::InstallCli { backend: kind, update },
            ) {
                execute_tos_action(ctx, acrux, action);
            }
        }
        Ask::ReviewTos(subject) => {
            crate::ui::menus::tos_modal::request_tos_or_run(
                acrux,
                subject,
                crate::ui::tos::TosAction::ReviewOnly,
            );
        }
        Ask::SignIn(kind) => sign_in(acrux, kind),
        Ask::CheckAgents => {
            acrux.send(Cmd::DetectAgents);
            acrux.set_toast("Checking the agents again");
        }
        Ask::Connect { url, token, workspace, fingerprint } => {
            form.apply(&mut acrux.config, &mut acrux.prefs);
            acrux.apply_config();
            acrux.send(Cmd::Connect { url, token, workspace, fingerprint });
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
                ctx.copy_text(pairing_link(url, &s.remote_token, s.remote_fingerprint.as_deref()));
                acrux.set_toast("Copied the pairing link");
            }
        }
        Ask::RemoteControl(true) => {
            let cwd = acrux.active_state().map(|s| s.cwd.clone()).filter(|c| std::path::Path::new(c).is_dir());
            let cwd = cwd.map(std::path::PathBuf::from).or_else(|| std::env::current_dir().ok()).unwrap_or_default();
            let repaint = ctx.clone();
            if let Err(error) = crate::orbit::claude_rc::start(&cwd, move || repaint.request_repaint()) {
                acrux.set_toast(error);
            }
        }
        Ask::RemoteControl(false) => crate::orbit::claude_rc::stop(),
        Ask::CopyRcLink(url) => {
            ctx.copy_text(url);
            acrux.set_toast("Copied the Claude Remote Control link");
        }
        Ask::OpenUrl(url) => ctx.open_url(egui::OpenUrl::new_tab(url)),
        Ask::OpenEventLog => {
            if demo {
                acrux.set_toast("Not in the demo");
            } else if let Some(path) = crate::event_log::path()
                && let Err(error) = crate::ui::files::open("", &path.to_string_lossy())
            {
                acrux.set_toast(error);
            }
        }
        Ask::CopyFolder => {
            if let Some(dir) = crate::config_dir() {
                ctx.copy_text(dir.display().to_string());
                acrux.set_toast("Copied the settings folder's path");
            }
        }
        Ask::Cloud(job) => {
            let report = acrux.menus.form.report.clone();
            shared::job(acrux, job, form.active_location(), Some(report));
        }
        Ask::ConfigSync(_) | Ask::HostConfig(_) if demo => {
            acrux.set_toast("Not in the demo");
        }
        Ask::ConfigSync(job) => {
            let mut config = acrux.config.clone();
            let mut prefs = acrux.prefs.clone();
            form.apply(&mut config, &mut prefs);
            let doing = match job {
                sync::SetupJob::Status => "Reading the config repositories…",
                sync::SetupJob::Pull => "Pulling configs…",
                sync::SetupJob::Push => "Pushing configs…",
                sync::SetupJob::Both => "Syncing configs…",
                sync::SetupJob::Merge(_) => "Merging config branches…",
            };
            background(ctx, acrux, doing, move || {
                let report = sync::config_sync(&config, job);
                (report.ok, format!("{}\n{}", report.summary, report.details))
            });
        }
        Ask::HostConfig(download) => {
            acrux.prefs.save();
            let prefs = acrux.prefs.clone();
            let dotfiles = crate::ui::dotfiles::folder();
            let doing = if download { "Downloading the config…" } else { "Uploading the config…" };
            background(ctx, acrux, doing, move || {
                let run = if download { config_host::pull } else { config_host::push };
                match run(&prefs, dotfiles) {
                    Ok(text) => (true, text),
                    Err(e) => (false, e),
                }
            });
        }
    }
    false
}

/// Runs the agent's own sign-in command in a terminal (also `/login`).
pub fn sign_in(acrux: &mut Acrux, kind: BackendKind) {
    match system::sign_in_command(kind) {
        Some(command) => terminal(acrux, Some(command)),
        None => acrux.set_toast(format!("{} needs no sign-in", kind.label())),
    }
}

/// Opens Settings on the Claude Remote Control part of Bridges (`/rc`).
pub fn open_remote_control(acrux: &mut Acrux) {
    let state = acrux.active_state();
    let mut draft = draft(acrux, state.as_deref());
    draft.link_type = 1;
    acrux.menus.form.draft = Some(draft);
    acrux.menus.tab = super::SettingsTab::Bridges;
    acrux.overlay = crate::ui::Overlay::Settings;
}

/// Opens a Claude Remote Control session link in the browser (also `/rc <link>`).
pub fn join_remote_control(ctx: &Context, link: &str) -> Result<(), &'static str> {
    let link = link.trim();
    if !link.starts_with("https://claude.ai/") {
        return Err("A Remote Control link starts with https://claude.ai/");
    }
    ctx.open_url(egui::OpenUrl::new_tab(link));
    Ok(())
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

/// Runs the action that was gated behind the Terms of Service consent modal.
pub(crate) fn execute_tos_action(_ctx: &Context, acrux: &mut Acrux, action: crate::ui::tos::TosAction) {
    match action {
        crate::ui::tos::TosAction::InstallCli { backend, update } => {
            terminal(acrux, system::install_command(backend, update));
        }
        crate::ui::tos::TosAction::EnableApi { provider } => {
            acrux.set_toast(format!("{} enabled", provider.label()));
        }
        crate::ui::tos::TosAction::ReviewOnly => {}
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
