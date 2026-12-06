//! Agents (Deck's Settings: default agent, effort, models, Ollama, usage budgets), Accounts
//! (mobile's tab: install and sign in, in a terminal window) and Editor.

use egui::Ui;

use super::Ask;
use super::form::{EDITORS, EFFORTS, Form, INHERIT, MODEL_PICKS};
use super::kit::{Input, boxed, button, choice, field, hint, input, note, pill, row, section};
use crate::orbit::agents::AgentAvailability;
use crate::orbit::backend::BackendKind;
use crate::orbit::modes::modes_for;
use crate::orbit::state::AppState;
use crate::ui::icons::Icon;
use crate::ui::sidebar::AGENTS;
use crate::ui::style::Tokens;
use crate::ui::system;
use crate::ui::tool::Category;
use crate::ui::typography::{CONTROL, Ink};
use crate::ui::widgets::Btn;

/// Pills for a text value among `options` (case-insensitive).
fn pick(ui: &mut Ui, options: &[&str], value: &mut String, fallback: usize, t: &Tokens) {
    let mut i = options.iter().position(|o| o.eq_ignore_ascii_case(value)).unwrap_or(fallback);
    if choice(ui, options, &mut i, t) {
        *value = options[i].to_owned();
    }
}

pub fn defaults(ui: &mut Ui, form: &mut Form, t: &Tokens) {
    section(ui, Category::Agent, Icon::Spark, "New sessions", "What a new session starts with", t, |ui| {
        field(ui, "Default agent", t, |ui| {
            let labels = AGENTS.map(BackendKind::label);
            let mut i = AGENTS.iter().position(|k| *k == form.agent).unwrap_or(0);
            if choice(ui, &labels, &mut i, t) {
                form.agent = AGENTS[i];
            }
        });
        field(ui, "Default effort", t, |ui| pick(ui, &EFFORTS, &mut form.effort, 1, t));
        if !form.model.is_empty() {
            let name = format!("Effort for {}", form.model);
            field(ui, &name, t, |ui| {
                let options: Vec<&str> = std::iter::once(INHERIT).chain(EFFORTS).collect();
                pick(ui, &options, &mut form.model_effort, 0, t);
            });
        }
    });
    section(ui, Category::Agent, Icon::Spark, "Default modes", "Choose how each agent starts new sessions", t, |ui| {
        for (kind, mode) in AGENTS.into_iter().zip(&mut form.startup_modes) {
            field(ui, kind.label(), t, |ui| {
                let modes = modes_for(kind);
                let labels: Vec<_> = std::iter::once("Use usual mode")
                    .chain(modes.iter().map(|option| option.name.as_str()))
                    .collect();
                let mut selected = modes.iter()
                    .position(|option| Some(option.id.as_str()) == mode.as_deref())
                    .map_or(0, |i| i + 1);
                if choice(ui, &labels, &mut selected, t) {
                    *mode = selected.checked_sub(1).map(|i| modes[i].id.clone());
                }
            });
        }
    });
    section(ui, Category::Read, Icon::Bolt, "Default models", "Blank keeps the agent's own choice", t, |ui| {
        for ((kind, model), picks) in AGENTS.into_iter().zip(&mut form.models).zip(MODEL_PICKS) {
            field(ui, kind.label(), t, |ui| {
                input(ui, &format!("{} model", kind.label()), model, "Agent default", Input::Code, t);
                row(ui, |ui| {
                    for each in picks {
                        if pill(ui, None, each, model == each, t) {
                            *model = (*each).to_owned();
                        }
                    }
                });
            });
        }
    });
    section(ui, Category::Exec, Icon::Cpu, "Local LLM", "Ollama or a compatible server", t, |ui| {
        field(ui, "Server address", t, |ui| {
            input(ui, "Server address", &mut form.ollama_url, "127.0.0.1:11434", Input::Code, t);
            hint(ui, "A local session that is already running keeps the old address.", t);
        });
    });
    section(ui, Category::Edit, Icon::Chart, "Usage budgets", "Tokens per window, for the usage meters", t, |ui| {
        let names = ["Antigravity, 5 hours", "Antigravity, 7 days", "Claude, 5 hours", "Claude, 7 days"];
        for (name, cap) in names.into_iter().zip(&mut form.caps) {
            field(ui, name, t, |ui| {
                input(ui, name, cap, "25M", Input::Code, t);
            });
        }
    });
}

pub fn editor(ui: &mut Ui, form: &mut Form, t: &Tokens) {
    section(ui, Category::Read, Icon::Terminal, "Terminal editor", "For editing files from the conversation", t, |ui| {
        row(ui, |ui| {
            for (id, label) in EDITORS {
                if pill(ui, None, label, form.editor == id, t) {
                    form.editor = id.to_owned();
                }
            }
        });
        field(ui, "Custom command (leave as auto to follow $VISUAL / $EDITOR)", t, |ui| {
            input(ui, "Editor command", &mut form.editor, "auto (or micro, nano, nvim, vim)", Input::Code, t);
        });
        hint(ui, "Right-click a conversation file card and choose Open in terminal editor.", t);
    });
}

pub fn accounts(ui: &mut Ui, state: Option<&AppState>, t: &Tokens) -> Option<Ask> {
    let mut asked = None;
    let sub = "Install, update, and sign in to your agents";
    section(ui, Category::Edit, Icon::Shield, "Agent accounts", sub, t, |ui| {
        for kind in AGENTS {
            let status = state.and_then(|s| s.agent_registry.get(kind));
            let availability = status.map(|s| s.availability);
            let installed = availability.is_some_and(|a| a != AgentAvailability::NotInstalled);
            boxed(ui, t, |ui| {
                let g = CONTROL.galley(ui, kind.label(), t.ink(Ink::Primary));
                let (r, _) = ui.allocate_exact_size(g.size(), egui::Sense::hover());
                ui.painter().galley(r.min, g, t.text);
                let (text, colour) = match availability {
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
                        if button(ui, Btn::Secondary, None, setup, true, t) {
                            asked = Some(Ask::Install(kind, installed));
                        }
                    } else if let Some(url) = system::install_page(kind)
                        && button(ui, Btn::Secondary, None, "Open downloads", true, t)
                    {
                        asked = Some(Ask::OpenUrl(url.to_owned()));
                    }
                    if system::sign_in_command(kind).is_some()
                        && button(ui, Btn::Primary, None, "Sign in", installed, t)
                    {
                        asked = Some(Ask::SignIn(kind));
                    }
                    if button(ui, Btn::Ghost, None, "Terms", true, t) {
                        asked = Some(Ask::ReviewTos(crate::ui::tos::TosSubject::Cli(kind)));
                    }
                });
            });
        }
        if button(ui, Btn::Ghost, Some(Icon::Refresh), "Check again", state.is_some(), t) {
            asked = Some(Ask::CheckAgents);
        }
    });
    asked
}
