//! Agents (Deck's Settings: default agent, effort, models, Ollama, usage budgets) and Editor.

use egui::Ui;

use super::form::{EDITORS, EFFORTS, Form, INHERIT, MODEL_PICKS};
use super::kit::{Input, checkbox, choice, field, hint, input, input_multiline, pill, row, section};
use crate::orbit::backend::BackendKind;
use crate::orbit::modes::modes_for;
use crate::ui::icons::Icon;
use crate::ui::sidebar::AGENTS;
use crate::ui::style::Tokens;
use crate::ui::tool::Category;

/// Pills for a text value among `options` (case-insensitive).
fn pick(ui: &mut Ui, options: &[&str], value: &mut String, fallback: usize, t: &Tokens) {
    let mut i = options.iter().position(|o| o.eq_ignore_ascii_case(value)).unwrap_or(fallback);
    if choice(ui, options, &mut i, t) {
        *value = options[i].to_owned();
    }
}

pub fn defaults(ui: &mut Ui, form: &mut Form, codex: &[String], t: &Tokens) {
    section(ui, Category::Agent, Icon::Spark, "New sessions", "What a new session starts with", t, |ui| {
        field(ui, "Default agent", t, |ui| {
            let labels = AGENTS.map(BackendKind::label);
            let mut i = AGENTS.iter().position(|k| *k == form.agent).unwrap_or(0);
            if choice(ui, &labels, &mut i, t) {
                form.agent = AGENTS[i];
            }
        });
        field(ui, "Default effort", t, |ui| {
            let saved = form.effort.clone();
            let mut options = EFFORTS.to_vec();
            if !options.iter().any(|e| e.eq_ignore_ascii_case(&saved)) {
                options.push(&saved);
            }
            pick(ui, &options, &mut form.effort, 1, t);
        });
        if !form.model.is_empty() && !form.model_levels.is_empty() {
            let name = format!("Effort for {}", form.model);
            field(ui, &name, t, |ui| {
                let options: Vec<&str> = std::iter::once(INHERIT).chain(form.model_levels.iter().map(String::as_str)).collect();
                pick(ui, &options, &mut form.model_effort, 0, t);
            });
        }
    });
    section(
        ui,
        Category::Read,
        Icon::Chat,
        "Prompt overlay",
        "Instructions for new chats",
        t,
        |ui| {
            checkbox(ui, &mut form.runtime_note, "Include app runtime instructions", t);
            field(ui, "Custom instructions", t, |ui| {
                input_multiline(ui, "Custom instructions", &mut form.custom_instructions,
                    "Optional first-turn instructions", 3, t);
            });
            let custom = form.custom_instructions.trim();
            let runtime = if form.runtime_note { "App instructions where supported" } else { "" };
            let title = if form.auto_title { crate::orbit::title::build_instruction(&form.title_prompt) } else { String::new() };
            let preview = [runtime, &title, custom, "Your message"].into_iter()
                .filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n\n");
            hint(ui, &format!("Preview for a new unnamed chat\n{preview}"), t);
            if !form.runtime_note || !form.custom_instructions.is_empty() {
                row(ui, |ui| {
                    if pill(ui, None, "Reset overlay", false, t) {
                        form.runtime_note = true;
                        form.custom_instructions.clear();
                    }
                });
            }
        },
    );
    section(
        ui,
        Category::Read,
        Icon::Chat,
        "Conversation titles",
        "Let the model name new chats on the first reply",
        t,
        |ui| {
            checkbox(ui, &mut form.auto_title, "Generate conversation titles", t);
            if form.auto_title {
                field(ui, "Title prompt", t, |ui| {
                    input_multiline(
                        ui,
                        "Title prompt",
                        &mut form.title_prompt,
                        crate::orbit::title::DEFAULT_TITLE_PROMPT,
                        3,
                        t,
                    );
                    let customized = !crate::orbit::title::normalize_prompt_for_storage(&form.title_prompt).is_empty();
                    if customized {
                        row(ui, |ui| {
                            if pill(ui, None, "Reset default", false, t) {
                                form.title_prompt = crate::orbit::title::DEFAULT_TITLE_PROMPT.to_owned();
                            }
                        });
                    }
                    hint(
                        ui,
                        "Sent on the first turn of an unnamed chat. Leave blank or reset for a short title in your language.",
                        t,
                    );
                });
            }
        },
    );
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
        let codex: Vec<_> = codex.iter().map(String::as_str).collect();
        for ((kind, model), picks) in AGENTS.into_iter().zip(&mut form.models).zip(MODEL_PICKS) {
            let picks = if kind == BackendKind::Codex { &codex[..] } else { picks };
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
