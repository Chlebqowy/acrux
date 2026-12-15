//! Settings > Accounts: installing and signing in to the agents inside Acrux. The rows are
//! Acrux's; the sign-in and install boxes are Orbit mobile's (`android-egui/src/settings_ui.rs`,
//! `accounts_tab`). Sign-ins run over pipes (`orbit::auth`, as for a paired phone), installers
//! too; Ollama's asks questions, so it runs in a terminal tab.

use std::sync::{Arc, Mutex, MutexGuard};

use egui::{Sense, Stroke, StrokeKind, Ui, vec2};
use serde_json::{Value, json};
use tokio::sync::broadcast::{self, error::RecvError};

use super::{Ask, direct_api};
use super::kit::{Input, boxed, button, hint, input_w, label, note, pre_log, row, section};
use crate::orbit::agents::AgentAvailability;
use crate::orbit::auth::{AuthManager, run_piped};
use crate::orbit::backend::BackendKind;
use crate::orbit::core::Cmd;
use crate::orbit::remote::RemoteBins;
use crate::orbit::state::AppState;
use crate::ui::icons::Icon;
use crate::ui::sidebar::AGENTS;
use crate::ui::style::{S2, S3, Tokens};
use crate::ui::tool::Category;
use crate::ui::typography::{CONTROL, DEVICE_CODE, Ink};
use crate::ui::widgets::{Btn, button_width};
use crate::ui::{Acrux, Overlay, system, terminal};

const LOG_CAP: usize = 6000;

/// What the running (or last) sign-in and install reported.
#[derive(Debug, Default, Clone)]
struct Live {
    auth_running: bool,
    auth_backend: Option<BackendKind>,
    url: String,
    url_auto: Option<String>,
    url_manual: Option<String>,
    url_device: Option<String>,
    device_code: Option<String>,
    auth_logs: String,
    setup_running: bool,
    setup_backend: Option<BackendKind>,
    setup_logs: String,
    /// An agent changed: check them again.
    recheck: bool,
    /// A flow started: scroll to its box.
    reveal: bool,
}

fn trim_log(s: &mut String) {
    if s.len() > LOG_CAP {
        let mut cut = s.len() - LOG_CAP;
        while !s.is_char_boundary(cut) {
            cut += 1;
        }
        s.drain(..cut);
    }
}

impl Live {
    fn start_auth(&mut self, kind: BackendKind) {
        *self = Live {
            auth_running: true,
            auth_backend: Some(kind),
            auth_logs: format!("Starting {} sign-in…\n", kind.label()),
            setup_running: self.setup_running,
            setup_backend: self.setup_backend,
            setup_logs: std::mem::take(&mut self.setup_logs),
            recheck: self.recheck,
            reveal: true,
            ..Live::default()
        };
    }

    fn start_setup(&mut self, kind: BackendKind, command: &str) {
        self.setup_running = true;
        self.setup_backend = Some(kind);
        self.setup_logs = format!("$ {command}\n");
        self.reveal = true;
    }

    /// Applies one event; returns a toast when something finished.
    fn apply(&mut self, value: &Value) -> Option<String> {
        let text = |key: &str| value[key].as_str().unwrap_or_default();
        let ok = value["ok"].as_bool().unwrap_or(false);
        let kind = text("type");
        // A stopped sign-in may still have events on the way.
        if kind.starts_with("auth:") && !self.auth_running {
            return None;
        }
        match kind {
            "auth:started" => self.auth_logs = format!("$ {}\n", text("command")),
            "auth:url" => {
                let url = text("url").to_owned();
                self.url.clone_from(&url);
                match text("kind") {
                    "device" => self.url_device = Some(url),
                    "auto" => self.url_auto = Some(url),
                    _ => self.url_manual = Some(url),
                }
            }
            "auth:device_code" => self.device_code = Some(text("code").to_owned()),
            "auth:log" => {
                self.auth_logs.push_str(text("text"));
                trim_log(&mut self.auth_logs);
            }
            "auth:done" => {
                self.auth_running = false;
                self.recheck = true;
                let name = self.auth_backend.map_or("the agent", BackendKind::label);
                if !ok {
                    return Some(format!("Sign-in to {name} failed: see Settings > Accounts"));
                }
                self.device_code = None;
                self.url.clear();
                return Some(format!("Signed in to {name}"));
            }
            "setup:log" => {
                self.setup_logs.push_str(text("text"));
                trim_log(&mut self.setup_logs);
            }
            "setup:done" => {
                self.setup_running = false;
                self.recheck = true;
                let name = self.setup_backend.map_or("The agent", BackendKind::label);
                return Some(if ok {
                    format!("{name} installed")
                } else {
                    format!("{name} install failed: see Settings > Accounts")
                });
            }
            _ => {}
        }
        None
    }
}

/// The channel the CLIs report on, made on first use.
#[derive(Clone)]
struct Link {
    auth: AuthManager,
    events: broadcast::Sender<String>,
}

#[derive(Default)]
pub struct Accounts {
    live: Arc<Mutex<Live>>,
    link: Option<Link>,
    reply: String,
    pub(super) direct: direct_api::Direct,
}

impl std::fmt::Debug for Accounts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Accounts").field("live", &self.live).finish_non_exhaustive()
    }
}

fn lock(live: &Mutex<Live>) -> MutexGuard<'_, Live> {
    live.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn link(acrux: &mut Acrux) -> Link {
    if let Some(link) = &acrux.menus.form.accounts.link {
        return link.clone();
    }
    let (events, mut rx) = broadcast::channel::<String>(256);
    let (live, toast, ctx) = (acrux.menus.form.accounts.live.clone(), acrux.toast_tx.clone(), acrux.ctx.clone());
    acrux.rt.spawn(async move {
        loop {
            match rx.recv().await {
                Ok(text) => {
                    if let Ok(value) = serde_json::from_str::<Value>(&text)
                        && let Some(done) = lock(&live).apply(&value)
                    {
                        let _ = toast.send(done);
                    }
                    ctx.request_repaint();
                }
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => break,
            }
        }
    });
    let link = Link { auth: AuthManager::default(), events };
    acrux.menus.form.accounts.link = Some(link.clone());
    link
}

/// Checks the agents again after a sign-in or install finished.
pub fn poll(acrux: &mut Acrux) {
    direct_api::poll(acrux);
    let recheck = std::mem::take(&mut lock(&acrux.menus.form.accounts.live).recheck);
    if recheck {
        acrux.send(Cmd::DetectAgents);
    }
}

/// The agent's name in `auth:*` messages. Kimi signs in inside its own TUI and a local model needs
/// none, so neither may ever reach (or cancel) agy's sign-in.
fn id(kind: BackendKind) -> Option<&'static str> {
    match kind {
        BackendKind::Claude => Some("claude"),
        BackendKind::Codex => Some("codex"),
        BackendKind::Agy => Some("agy"),
        BackendKind::Local | BackendKind::Kimi => None,
    }
}

/// Runs the agent's own sign-in command (also `/login`).
pub fn sign_in(acrux: &mut Acrux, kind: BackendKind) {
    if system::sign_in_command(kind).is_none() {
        acrux.set_toast(format!("{} needs no sign-in", kind.label()));
        return;
    }
    let Some(name) = id(kind) else {
        // Mobile does the same: Kimi's own TUI runs `/login`, we never handle its credentials.
        acrux.open_terminal(None, terminal::Shell::Agent(kind));
        acrux.overlay = Overlay::None;
        acrux.set_toast(format!("Run /login in the {} terminal", kind.label()));
        return;
    };
    if lock(&acrux.menus.form.accounts.live).auth_running {
        acrux.set_toast("A sign-in is already running: stop it first");
        return;
    }
    acrux.menus.form.accounts.reply.clear();
    lock(&acrux.menus.form.accounts.live).start_auth(kind);
    if acrux.demo.is_some() {
        demo_sign_in(&mut lock(&acrux.menus.form.accounts.live), kind);
        return;
    }
    let link = link(acrux);
    let cwd = std::env::current_dir().unwrap_or_default();
    acrux.rt.spawn(async move {
        let bins = Arc::new(RemoteBins::default());
        link.auth.start(name, "", &cwd, bins, link.events.clone()).await;
    });
}

pub fn reply(acrux: &mut Acrux, text: String) {
    let Some(kind) = lock(&acrux.menus.form.accounts.live).auth_backend else { return };
    let Some(name) = id(kind) else { return };
    let Some(link) = acrux.menus.form.accounts.link.clone() else { return };
    let toast = acrux.toast_tx.clone();
    acrux.rt.spawn(async move {
        if let Err(error) = link.auth.send_input(name, text).await {
            let _ = toast.send(error);
        }
    });
}

pub fn stop(acrux: &mut Acrux) {
    let kind = {
        let mut live = lock(&acrux.menus.form.accounts.live);
        live.auth_running = false;
        live.device_code = None;
        live.url.clear();
        live.auth_logs.push_str("\nStopped.\n");
        live.auth_backend
    };
    if let (Some(name), Some(link)) = (kind.and_then(id), acrux.menus.form.accounts.link.clone()) {
        acrux.rt.spawn(async move {
            link.auth.cancel(name).await;
        });
    }
}

/// The shell that runs `command`, one of [`system::install_command`]'s constants.
fn shell(command: &str) -> (&'static str, [&str; 3]) {
    if cfg!(windows) { ("cmd", ["/D", "/C", command]) } else { ("sh", ["-e", "-c", command]) }
}

/// Installs or updates, after the Terms of Service gate.
pub fn install(acrux: &mut Acrux, kind: BackendKind, update: bool) {
    let Some(command) = system::install_command(kind, update) else { return };
    if lock(&acrux.menus.form.accounts.live).setup_running {
        acrux.set_toast("Another install is still running");
        return;
    }
    if acrux.demo.is_some() {
        let mut live = lock(&acrux.menus.form.accounts.live);
        live.start_setup(kind, command);
        live.apply(&json!({ "type": "setup:log", "text": "\nadded 3 packages in 12s\n" }));
        return;
    }
    let (program, args) = shell(command);
    // Ollama's installers ask for agreements or a password: they need a terminal.
    if kind == BackendKind::Local {
        let launch = apphost::Launch { program: program.into(), args: args.map(Into::into).to_vec(), cwd: None };
        let title = Some(format!("Install · {}", kind.label()));
        acrux.add_terminal(None, None, terminal::Shell::Default, Some(launch), title);
        acrux.overlay = Overlay::None;
        acrux.set_toast("Press \"Check again\" in Accounts when it is done");
        return;
    }
    lock(&acrux.menus.form.accounts.live).start_setup(kind, command);
    let link = link(acrux);
    let command = command.to_owned();
    acrux.rt.spawn(async move {
        let code = run_piped(installer(&command), &link.events).await;
        let _ = link.events.send(json!({ "type": "setup:done", "ok": code == 0 }).to_string());
    });
}

fn installer(command: &str) -> tokio::process::Command {
    let (program, args) = shell(command);
    let mut cmd = tokio::process::Command::new(program);
    #[cfg(windows)]
    {
        // `raw_arg`: `cmd` reads the line itself, quotes and all.
        cmd.args(&args[..2]).raw_arg(args[2]).creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    cmd.args(args);
    cmd
}

/// Screenshots and tests: what a sign-in looks like, without running anything.
fn demo_sign_in(live: &mut Live, kind: BackendKind) {
    let command = if kind == BackendKind::Codex { "codex login --device-auth" } else { system::sign_in_command(kind).unwrap_or_default() };
    live.apply(&json!({ "type": "auth:started", "command": command }));
    let (url, how) = match kind {
        BackendKind::Codex => ("https://auth.openai.com/codex/device", "device"),
        BackendKind::Claude => ("https://claude.ai/oauth/authorize?code=true", "manual"),
        _ => ("https://accounts.google.com/o/oauth2/v2/auth", "auto"),
    };
    live.apply(&json!({ "type": "auth:log", "text": format!("Open this page to sign in:\n{url}\n") }));
    live.apply(&json!({ "type": "auth:url", "url": url, "kind": how }));
    if how == "device" {
        live.apply(&json!({ "type": "auth:device_code", "code": "WXYZ-9876" }));
    }
}

pub fn show(ui: &mut Ui, accounts: &mut Accounts, state: Option<&AppState>, t: &Tokens) -> Option<Ask> {
    let mut asked = None;
    let live = lock(&accounts.live).clone();
    let sub = "Install, update, and sign in to your agents";
    section(ui, Category::Edit, Icon::Shield, "Agent accounts", sub, t, |ui| {
        for kind in AGENTS {
            let status = state.and_then(|s| s.agent_registry.get(kind));
            let availability = status.map(|s| s.availability);
            let installed = availability.is_some_and(|a| a != AgentAvailability::NotInstalled);
            boxed(ui, t, |ui| {
                let g = CONTROL.galley(ui, kind.label(), t.ink(Ink::Primary));
                let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                ui.painter().galley(r.min, g, t.text);
                let (text, colour) = match availability {
                    _ if live.auth_running && live.auth_backend == Some(kind) => ("Signing in…", t.muted),
                    _ if live.setup_running && live.setup_backend == Some(kind) => ("Installing…", t.muted),
                    Some(AgentAvailability::Ready) => ("Ready", t.success),
                    Some(AgentAvailability::NeedsAuth) => ("Needs sign-in", t.warning),
                    Some(AgentAvailability::NotInstalled) => ("Not installed", t.muted),
                    None => ("Not checked (open an agent tab)", t.muted),
                };
                note(ui, text, colour);
                if let Some(detail) = status.map(|s| s.detail.as_str()).filter(|d| !d.is_empty()) {
                    hint(ui, detail, t);
                }
                let setup = if installed { "Update" } else { "Install" };
                row(ui, |ui| {
                    if system::install_command(kind, installed).is_some() {
                        if button(ui, Btn::Secondary, None, setup, !live.setup_running, t) {
                            asked = Some(Ask::Install(kind, installed));
                        }
                    } else if let Some(url) = system::install_page(kind)
                        && button(ui, Btn::Secondary, None, "Open downloads", true, t)
                    {
                        asked = Some(Ask::OpenUrl(url.to_owned()));
                    }
                    if system::sign_in_command(kind).is_some()
                        && button(ui, Btn::Primary, None, "Sign in", installed && !live.auth_running, t)
                    {
                        asked = Some(Ask::SignIn(kind));
                    }
                    if button(ui, Btn::Ghost, None, "Terms", true, t) {
                        asked = Some(Ask::ReviewTos(crate::ui::tos::TosSubject::Cli(kind)));
                    }
                });
            });
        }
        if live.setup_running || !live.setup_logs.is_empty() {
            boxed(ui, t, |ui| {
                label(ui, if live.setup_running { "Installing / updating…" } else { "Last install / update" }, t);
                pre_log(ui, "setup-log", &live.setup_logs, 280.0, t);
            });
            if live.reveal && live.setup_running {
                ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
            }
        }
        if live.auth_backend.is_some() {
            boxed(ui, t, |ui| sign_in_box(ui, &live, &mut accounts.reply, &mut asked, t));
            if live.reveal && live.auth_running {
                ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
            }
        }
        if button(ui, Btn::Ghost, Some(Icon::Refresh), "Check again", state.is_some(), t) {
            asked = Some(Ask::CheckAgents);
        }
    });
    direct_api::show(ui, &mut accounts.direct, &mut asked, t);
    // Keep revealing until the link is in, which makes the box taller.
    if live.reveal && (!live.url.is_empty() || !live.auth_running) {
        lock(&accounts.live).reveal = false;
    }
    asked
}

/// Mobile's sign-in box: one-time code, link buttons, hint, log and the code field.
fn sign_in_box(ui: &mut Ui, live: &Live, reply: &mut String, asked: &mut Option<Ask>, t: &Tokens) {
    if let Some(code) = &live.device_code {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(S2, 6.0);
            let g = DEVICE_CODE.galley(ui, code, t.text);
            let pad = vec2(S3, 6.0);
            let (r, _) = ui.allocate_exact_size(g.size() + pad * 2.0, Sense::hover());
            let line = Stroke::new(1.0, t.line);
            ui.painter().rect(r, t.surface.ctrl_radius, t.raised, line, StrokeKind::Inside);
            ui.painter().galley(r.min + pad, g, t.text);
            if button(ui, Btn::Primary, Some(Icon::Copy), "Copy code", true, t) {
                *asked = Some(Ask::CopyText(code.clone(), "one-time code"));
            }
        });
    }
    if !live.url.is_empty() {
        // The browser is on this computer, so the link that finishes by itself comes first.
        let primary = live.url_device.as_ref().or(live.url_auto.as_ref()).or(live.url_manual.as_ref());
        let primary = primary.unwrap_or(&live.url);
        let is_device = Some(primary) == live.url_device.as_ref();
        let is_manual = !is_device && Some(primary) == live.url_manual.as_ref();
        let secondary = live.url_manual.as_ref().filter(|u| !is_device && *u != primary);
        row(ui, |ui| {
            if button(ui, Btn::Primary, None, "Open sign-in page", true, t) {
                *asked = Some(Ask::OpenUrl(primary.clone()));
            }
            if button(ui, Btn::Secondary, None, "Copy link", true, t) {
                *asked = Some(Ask::CopyText(primary.clone(), "sign-in link"));
            }
            if let Some(url) = secondary
                && button(ui, Btn::Ghost, None, "Use a code instead", true, t)
            {
                *asked = Some(Ask::OpenUrl(url.clone()));
            }
        });
        hint(
            ui,
            if is_device {
                "Copy the one-time code above, open the sign-in page, and enter it. Acrux finishes automatically."
            } else if is_manual {
                "After signing in, copy the code the page shows and paste it below."
            } else {
                "Sign in in the browser; Acrux finishes the login automatically."
            },
            t,
        );
    }
    if !live.auth_logs.is_empty() {
        pre_log(ui, "auth-log", &live.auth_logs, 140.0, t);
    }
    if !live.auth_running {
        return;
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = S2;
        if live.url_device.is_none() && live.device_code.is_none() {
            let others = button_width(ui, None, "Send") + button_width(ui, None, "Stop") + S2 * 2.0;
            let w = (ui.available_width() - others).max(60.0);
            let hint = "Paste auth code (if prompted)…";
            let field = input_w(ui, w, "Sign-in code", reply, hint, Input::Secret, t);
            let submitted = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let can = !reply.trim().is_empty();
            if (button(ui, Btn::Secondary, None, "Send", can, t) || submitted) && can {
                *asked = Some(Ask::Reply(reply.trim().to_owned()));
                reply.clear();
            }
        }
        if button(ui, Btn::Ghost, None, "Stop", true, t) {
            *asked = Some(Ask::StopSignIn);
        }
    });
}
