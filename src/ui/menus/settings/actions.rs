//! What Settings does outside the sheet: starting the draft, saving it, and the buttons that
//! act (accounts, bridges, sync, links).

use std::sync::{Arc, Mutex};

use egui::Context;

use super::accounts;
use super::form::Form;
use crate::orbit::backend::BackendKind;
use crate::orbit::config::{AppConfig, ThemeMode};
use crate::orbit::config_host;
use crate::orbit::core::Cmd;
use crate::orbit::state::AppState;
use crate::orbit::theme::{Theme, save_custom_colours};
use crate::orbit::sync;
use crate::ui::cloud as shared;
use crate::ui::Acrux;

/// A button that acts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ask {
    Install(BackendKind, bool),
    SignIn(BackendKind),
    /// A line for the running sign-in (the code its page showed).
    Reply(String),
    StopSignIn,
    CopyText(String, &'static str),
    ReviewTos(crate::ui::tos::TosSubject),
    DirectApi(super::direct_api::DirectAsk),
    CheckAgents,
    Connect { url: String, token: String, workspace: String, fingerprint: Option<String> },
    Disconnect,
    ToggleShare,
    CopyPairing,
    PairDecision(bool),
    ForgetDevices,
    /// A computer let this one in: keep the new peer.
    SavePaired,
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
    acrux.prefs.sync_peers();
    let model = state.map_or("", |s| s.current_model.as_str());
    let custom = if acrux.theme.mode == ThemeMode::Custom { acrux.theme.clone() } else { Theme::load(ThemeMode::Custom) };
    let mut form = Form::new(&acrux.config, &acrux.prefs, model, custom.custom_colours());
    if let Some(state) = state {
        form.model_levels = crate::ui::models::effort_options(state).into_iter().map(|row| row.id).collect();
    }
    form.schemes = custom.schemes.clone();
    form.schemes_was = custom.schemes;
    form
}

/// Applies and saves the draft. `false`: a settings file could not be written.
pub fn save(acrux: &mut Acrux, form: &Form) -> bool {
    if form.palette != form.palette_was || form.schemes != form.schemes_was {
        let result = if acrux.active_custom_theme().is_some() {
            acrux.apply_saved_custom_colours(&form.palette, &form.schemes)
        } else if acrux.demo.is_none() {
            save_custom_colours(&form.palette, &form.schemes)
        } else {
            Ok(())
        };
        if let Err(e) = result {
            acrux.menus.form.error = e;
            return false;
        }
    }
    let previous = (acrux.config.clone(), acrux.prefs.clone());
    form.apply(&mut acrux.config, &mut acrux.prefs);
    acrux.prefs.shortcuts.clone_from(&form.shortcuts);
    if let Err(error) = acrux.try_apply_config() {
        (acrux.config, acrux.prefs) = previous;
        acrux.menus.form.error = error;
        return false;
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
        Ask::SignIn(kind) => accounts::sign_in(acrux, kind),
        Ask::Reply(text) => accounts::reply(acrux, text),
        Ask::StopSignIn => accounts::stop(acrux),
        Ask::CopyText(text, what) => {
            ctx.copy_text(text);
            acrux.set_toast(format!("Copied the {what}"));
        }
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
            acrux.send(Cmd::DisconnectPeer);
            acrux.set_toast("Reconnecting to this computer's agent");
        }
        Ask::ToggleShare => acrux.send(Cmd::ToggleRemote),
        Ask::DirectApi(ask) => {
            if let Some(action) = super::direct_api::perform(acrux, ask) {
                execute_tos_action(ctx, acrux, action);
            }
        }
        Ask::CopyPairing => {
            if let Some(link) = acrux.active_state().and_then(|s| s.remote_link.clone()) {
                ctx.copy_text(link);
                acrux.set_toast("Copied the pairing link: it works once");
            }
        }
        Ask::PairDecision(accept) => acrux.send(Cmd::PairDecision(accept)),
        Ask::ForgetDevices => acrux.send(Cmd::ForgetDevices),
        Ask::SavePaired => {
            form.apply(&mut acrux.config, &mut acrux.prefs);
            acrux.apply_config();
            acrux.set_toast("Paired: press Use to drive that computer");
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
    let link = crate::orbit::claude_rc::join_link(link)?;
    ctx.open_url(egui::OpenUrl::new_tab(link));
    Ok(())
}

/// Runs the action that was gated behind the Terms of Service consent modal.
pub(crate) fn execute_tos_action(_ctx: &Context, acrux: &mut Acrux, action: crate::ui::tos::TosAction) {
    match action {
        crate::ui::tos::TosAction::InstallCli { backend, update } => {
            accounts::install(acrux, backend, update);
        }
        crate::ui::tos::TosAction::EnableApi { provider } => super::direct_api::enable(acrux, provider),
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
