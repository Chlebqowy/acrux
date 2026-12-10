//! Settings > Accounts > Direct APIs, copied from Orbit mobile
//! (`android-egui/src/settings_ui/direct_api_ui.rs`): API keys and endpoints for chat over
//! HTTPS without a CLI. The demo never reads or writes the key file, and makes no request.

use std::sync::{Arc, Mutex, PoisonError};

use egui::Ui;

use super::Ask;
use super::kit::{Input, boxed, button, field, hint, input, note, pill, row, section};
use crate::orbit::core::Cmd;
use crate::orbit::direct_api::{fetch_models, validate_url};
use crate::orbit::direct_settings::{CachedModel, DirectApiSettings};
use crate::ui::Acrux;
use crate::ui::icons::Icon;
use crate::ui::style::Tokens;
use crate::ui::tool::Category;
use crate::ui::tos::{ApiProvider, TosAction, TosSubject};
use crate::ui::widgets::Btn;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DirectAsk {
    Enable(ApiProvider),
    Disable(ApiProvider),
    Test(ApiProvider),
}

type Models = Result<Vec<(String, String)>, String>;

#[derive(Debug, Default)]
pub struct Direct {
    tab: ApiProvider,
    /// What is typed; `None` until the saved settings are read.
    draft: Option<DirectApiSettings>,
    saved: DirectApiSettings,
    /// The running "Test & fetch models".
    probe: Option<(ApiProvider, Arc<Mutex<Option<Models>>>)>,
    status: Option<(ApiProvider, Result<usize, String>)>,
}

fn direct(acrux: &mut Acrux) -> &mut Direct {
    &mut acrux.menus.form.accounts.direct
}

/// Reads the saved settings once, and takes in a finished test.
pub fn poll(acrux: &mut Acrux) {
    let demo = acrux.demo.is_some();
    let ui = direct(acrux);
    if ui.draft.is_none() {
        if !demo {
            ui.saved = DirectApiSettings::load();
        }
        ui.draft = Some(ui.saved.clone());
    }
    let done = ui.probe.as_ref().and_then(|(provider, slot)| {
        let result = slot.lock().unwrap_or_else(PoisonError::into_inner).take()?;
        Some((*provider, result))
    });
    let Some((provider, result)) = done else { return };
    ui.probe = None;
    match result {
        Ok(models) => {
            let count = models.len();
            let cached: Vec<CachedModel> = models.into_iter().map(|(id, name)| CachedModel { id, name }).collect();
            if let Some(draft) = &mut ui.draft {
                let entry = draft.entry_mut(provider);
                if entry.model.trim().is_empty()
                    && provider == ApiProvider::Custom
                    && let Some(first) = cached.first()
                {
                    entry.model.clone_from(&first.id);
                }
                entry.cached_models.clone_from(&cached);
            }
            ui.saved.entry_mut(provider).cached_models = cached;
            ui.status = Some((provider, Ok(count)));
            store(acrux);
            acrux.set_toast(format!("Connected · {count} models loaded"));
        }
        Err(error) => {
            ui.status = Some((provider, Err(error.clone())));
            acrux.set_toast(error);
        }
    }
}

fn store(acrux: &mut Acrux) -> bool {
    if acrux.demo.is_some() {
        return true;
    }
    let saved = direct(acrux).saved.save();
    if let Err(error) = &saved {
        acrux.set_toast(error.clone());
    }
    saved.is_ok()
}

/// Idle tabs of this agent start over, so they talk to the API (or the CLI again). Their
/// conversations stay in the sidebar.
fn restart_tabs(acrux: &mut Acrux, provider: ApiProvider) {
    if acrux.demo.is_some() {
        return;
    }
    for tab in acrux.session_tabs() {
        let Some(state) = tab.state() else { continue };
        if state.backend == provider.backend() && !state.remote_peer && !state.is_working() {
            tab.send(Cmd::NewSession { cwd: state.cwd.clone(), model: String::new(), mode: String::new() });
        }
    }
    acrux.send(Cmd::DetectAgents);
}

/// Runs after the Terms of Service gate.
pub fn enable(acrux: &mut Acrux, provider: ApiProvider) {
    let ui = direct(acrux);
    let Some(draft) = &mut ui.draft else { return };
    let entry = draft.entry_mut(provider);
    let was_ready = ui.saved.entry(provider).is_ready(provider);
    entry.enabled = true;
    *ui.saved.entry_mut(provider) = entry.clone();
    if !store(acrux) {
        return;
    }
    if !was_ready {
        restart_tabs(acrux, provider);
    }
    acrux.set_toast(format!("{} enabled", provider.label()));
}

pub(crate) fn perform(acrux: &mut Acrux, ask: DirectAsk) -> Option<TosAction> {
    let (DirectAsk::Enable(provider) | DirectAsk::Disable(provider) | DirectAsk::Test(provider)) = ask;
    let entry = direct(acrux).draft.as_ref()?.entry(provider).clone();
    let url = entry.effective_base_url(provider);
    if !matches!(ask, DirectAsk::Disable(_))
        && let Err(error) = validate_url(&url)
    {
        direct(acrux).status = Some((provider, Err(error.clone())));
        acrux.set_toast(error);
        return None;
    }
    match ask {
        DirectAsk::Enable(_) => {
            let subject = TosSubject::Api(provider);
            let action = TosAction::EnableApi { provider };
            return crate::ui::menus::tos_modal::request_tos_or_run(acrux, subject, action);
        }
        DirectAsk::Disable(_) => {
            let ui = direct(acrux);
            ui.saved.entry_mut(provider).enabled = false;
            if let Some(draft) = &mut ui.draft {
                draft.entry_mut(provider).enabled = false;
            }
            if store(acrux) {
                restart_tabs(acrux, provider);
                acrux.set_toast(format!("Disabled {}", provider.label()));
            }
        }
        DirectAsk::Test(_) if acrux.demo.is_some() => acrux.set_toast("Not in the demo"),
        DirectAsk::Test(_) => {
            let slot = Arc::new(Mutex::new(None));
            let ui = direct(acrux);
            ui.status = None;
            ui.probe = Some((provider, slot.clone()));
            let ctx = acrux.ctx.clone();
            acrux.rt.spawn(async move {
                let result = fetch_models(provider, &entry.api_key, &url).await;
                *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(result);
                ctx.request_repaint();
            });
        }
    }
    None
}

pub fn show(ui: &mut Ui, state: &mut Direct, asked: &mut Option<Ask>, t: &Tokens) {
    let sub = "Chat directly over HTTPS with your own API keys";
    section(ui, Category::Exec, Icon::Bolt, "Direct APIs (no CLI or bridge)", sub, t, |ui| {
        hint(
            ui,
            "Keys stay on this computer: they are never synced or sent to a paired device. Enabling an API sends that agent's chats straight to the provider, without its CLI. These chats are text only, with no tools or file access.",
            t,
        );
        row(ui, |ui| {
            for provider in ApiProvider::ALL {
                let short = match provider {
                    ApiProvider::Gemini => "Gemini",
                    ApiProvider::Anthropic => "Anthropic",
                    ApiProvider::OpenAi => "OpenAI",
                    ApiProvider::Kimi => "Kimi",
                    ApiProvider::Custom => "Custom",
                };
                let on = state.saved.entry(provider).is_ready(provider);
                let label = if on { format!("{short} ●") } else { short.to_owned() };
                if pill(ui, None, &label, state.tab == provider, t) {
                    state.tab = provider;
                }
            }
        });

        let provider = state.tab;
        let custom = provider == ApiProvider::Custom;
        let live = state.saved.entry(provider).is_ready(provider);
        let probing = state.probe.is_some();
        let Some(draft) = &mut state.draft else { return };
        let draft = draft.entry_mut(provider);
        // The id keeps each provider's fields apart.
        ui.push_id(provider.id(), |ui| boxed(ui, t, |ui| {
            if live {
                note(ui, &format!("{} · Active (Direct HTTPS)", provider.label()), t.success);
            } else {
                let off = if provider == ApiProvider::Kimi { "add an API key to enable it" } else { "using the CLI" };
                note(ui, &format!("{} · Off ({off})", provider.label()), t.text2);
            }
            let text = if custom { "API key (optional for local servers)" } else { "API key" };
            let empty = if custom { "Optional Bearer token…" } else { "Paste API key…" };
            field(ui, text, t, |ui| input(ui, "API key", &mut draft.api_key, empty, Input::Secret, t));

            let text = if custom { "Model ID (required)" } else { "Model ID (leave blank for default)" };
            let empty = if custom { "e.g. llama3.2 or deepseek/deepseek-chat" } else { provider.default_model() };
            field(ui, text, t, |ui| input(ui, "Model ID", &mut draft.model, empty, Input::Text, t));

            let text = if custom { "Base URL (OpenAI-compatible, required)" } else { "Base URL (optional override)" };
            let empty = if custom {
                "https://openrouter.ai/api/v1 or http://127.0.0.1:11434/v1"
            } else {
                provider.default_base_url()
            };
            field(ui, text, t, |ui| input(ui, "Base URL", &mut draft.base_url, empty, Input::Code, t));

            let key_ok = custom || !draft.api_key.trim().is_empty();
            let url_ok = !draft.effective_base_url(provider).is_empty();
            let can_enable = key_ok && url_ok && !draft.effective_model(provider).is_empty();
            row(ui, |ui| {
                let save = if live { "Save API settings" } else { "Enable direct API" };
                if button(ui, Btn::Primary, None, save, can_enable, t) {
                    *asked = Some(Ask::DirectApi(DirectAsk::Enable(provider)));
                }
                let test = if probing { "Testing…" } else { "Test & fetch models" };
                if button(ui, Btn::Secondary, Some(Icon::Refresh), test, key_ok && url_ok && !probing, t) {
                    *asked = Some(Ask::DirectApi(DirectAsk::Test(provider)));
                }
                if live && button(ui, Btn::Secondary, None, "Disable", true, t) {
                    *asked = Some(Ask::DirectApi(DirectAsk::Disable(provider)));
                }
                if button(ui, Btn::Ghost, None, "Terms", true, t) {
                    *asked = Some(Ask::ReviewTos(TosSubject::Api(provider)));
                }
            });

            match state.status.as_ref().filter(|(p, _)| *p == provider) {
                Some((_, Ok(n))) => {
                    note(ui, &format!("Connected · {n} models available in the chat model picker"), t.success);
                }
                Some((_, Err(error))) => note(ui, error, t.danger),
                None => {}
            }

            // Quick picks from the fetched models.
            if !draft.cached_models.is_empty() {
                let current = draft.effective_model(provider);
                row(ui, |ui| {
                    let picks: Vec<CachedModel> = draft.cached_models.iter().take(8).cloned().collect();
                    for model in picks {
                        if pill(ui, None, &model.name, current == model.id, t) {
                            draft.model = model.id;
                        }
                    }
                });
            }
        }));
    });
}
