//! Orbit Android's model grouping and effort selection, adapted to Acrux's engine IDs.

use std::collections::HashMap;

use crate::orbit::acp::ModelOption;
use crate::orbit::agents::AgentAvailability;
use crate::orbit::backend::BackendKind;
use crate::orbit::config::AppConfig;
use crate::orbit::state::{AppState, ConnectionState, PickerKind, PickerOption};

const EFFORT_ORDER: &[&str] = &["minimal", "low", "medium", "high", "xhigh", "max"];

/// Android's agent-tile caption uses the chosen model, or a setup state.
pub(super) fn agent_caption(
    config: &AppConfig,
    state: Option<&AppState>,
    backend: BackendKind,
) -> String {
    let availability = state.and_then(|s| s.agent_registry.get(backend)).map(|a| a.availability);
    if matches!(availability, Some(AgentAvailability::NeedsAuth | AgentAvailability::NotInstalled))
    {
        return "Needs setup".to_owned();
    }
    if let Some(state) = state.filter(|s| s.backend == backend)
        && let Some(choice) = model_options(state).into_iter().find(|row| row.active)
    {
        return short_label(&choice.label, &choice.id);
    }
    let options = fallback(backend);
    let id = config.default_model_for(backend);
    let id = id.as_deref().unwrap_or(options[0].0);
    let label = options
        .iter()
        .find(|(model, _)| id.eq_ignore_ascii_case(model))
        .map_or(id, |(_, label)| *label);
    short_label(label, id)
}

fn short_label(label: &str, id: &str) -> String {
    let lower = label.to_ascii_lowercase();
    let clean = match lower.find("(latest)") {
        Some(i) => format!("{}{}", label[..i].trim_end(), label[i + 8..].trim_start()),
        None => label.to_owned(),
    };
    let clean = clean.trim();
    if clean.chars().count() <= 20 {
        clean.to_owned()
    } else if id.chars().count() <= 20 {
        id.to_owned()
    } else {
        clean.chars().take(19).chain(std::iter::once('…')).collect()
    }
}

struct Variant<'a> {
    id: &'a str,
    effort: String,
}

fn variant<'a>(id: &'a str, label: &'a str) -> Option<(&'a str, &'a str, String)> {
    let label = label.trim_end();
    let (base_label, effort) = label.strip_suffix(')')?.rsplit_once('(')?;
    let base_label = base_label.trim_end();
    if base_label.is_empty() || effort.contains(['(', ')']) {
        return None;
    }
    let effort: String =
        effort.trim().to_ascii_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    let suffix = format!("-{effort}");
    if effort.is_empty() || id.len() <= suffix.len() || !id.to_ascii_lowercase().ends_with(&suffix)
    {
        return None;
    }
    Some((&id[..id.len() - suffix.len()], base_label, effort))
}

fn option(id: &str, label: &str, description: &str, active: bool) -> PickerOption {
    PickerOption {
        id: id.to_owned(),
        label: label.to_owned(),
        description: description.to_owned(),
        active,
    }
}

fn fallback(backend: BackendKind) -> &'static [(&'static str, &'static str)] {
    match backend {
        BackendKind::Agy => &[
            ("gemini-4-neon", "Gemini 4 Neon"),
            ("gemini-3-pro", "Gemini 3 Pro"),
            ("gemini-3-flash", "Gemini 3 Flash"),
            ("claude-opus", "Claude Opus"),
            ("claude-sonnet", "Claude Sonnet"),
        ],
        BackendKind::Claude => &[
            ("claude-sonnet-5-5", "Sonnet (latest)"),
            ("claude-opus-5-5", "Opus (latest)"),
            ("claude-haiku-5-5", "Haiku (latest)"),
            ("claude-fable-5-2", "Fable (latest)"),
            ("claude-mythos-5-2", "Mythos (latest, verified organizations only)"),
        ],
        BackendKind::Codex => &[
            ("default", "Codex default"),
            ("gpt-6.2-sol", "GPT-6.2 Sol"),
            ("gpt-6.2-astra", "GPT-6.2 Astra"),
            ("gpt-6.1-terra", "GPT-6.1 Terra"),
            ("o4-mini", "o4-mini"),
            ("o3", "o3"),
            ("gpt-5-codex", "GPT-5 Codex"),
        ],
        BackendKind::Local => &[("coder", "Qwen2.5-Coder 14B"), ("gemma4:12b", "Gemma 4")],
    }
}

struct Models<'a> {
    groups: HashMap<&'a str, Vec<Variant<'a>>>,
    base: Option<&'a str>,
    effort: String,
    live: &'a [ModelOption],
}

impl<'a> Models<'a> {
    fn new(state: &'a AppState) -> Self {
        let live: &[ModelOption] =
            if state.connection == ConnectionState::Connecting && state.session_id.is_none() {
                &[][..]
            } else {
                &state.models
            };
        let mut groups = HashMap::<_, Vec<_>>::new();
        let mut base = None;
        let mut effort = state.current_effort().to_ascii_lowercase();
        for model in live {
            if let Some((id, _, level)) = variant(&model.id, &model.name) {
                if model.id == state.current_model {
                    base = Some(id);
                    effort.clone_from(&level);
                }
                groups.entry(id).or_default().push(Variant { id: &model.id, effort: level });
            }
        }
        for group in groups.values_mut() {
            group.sort_by_key(|v| {
                EFFORT_ORDER.iter().position(|&e| e == v.effort).unwrap_or(EFFORT_ORDER.len())
            });
        }
        if base.is_none() && groups.contains_key(state.current_model.as_str()) {
            base = Some(state.current_model.as_str());
        }
        Self { groups, base, effort, live }
    }
}

pub(super) fn model_options(state: &AppState) -> Vec<PickerOption> {
    let models = Models::new(state);
    if models.live.is_empty() {
        return fallback(state.backend)
            .iter()
            .enumerate()
            .map(|(index, &(id, label))| {
                let current = state.current_model == id
                    || index == 0
                        && !fallback(state.backend)
                            .iter()
                            .any(|&(model, _)| state.current_model == model);
                option(id, label, id, current)
            })
            .collect();
    }
    let mut rows = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for model in models.live {
        if let Some((base, label, _)) = variant(&model.id, &model.name) {
            if !seen.insert(base) {
                continue;
            }
            let group = &models.groups[base];
            let choice = group
                .iter()
                .find(|row| row.effort == models.effort)
                .or_else(|| group.iter().find(|row| row.effort == "medium"))
                .unwrap_or(&group[(group.len() - 1) / 2]);
            let description =
                group.iter().map(|v| v.effort.as_str()).collect::<Vec<_>>().join(" · ");
            rows.push(option(choice.id, label, &description, models.base == Some(base)));
        } else if !models.groups.contains_key(model.id.as_str()) && seen.insert(&model.id) {
            let label = if model.name.is_empty() { &model.id } else { &model.name };
            rows.push(option(
                &model.id,
                label,
                &model.description,
                model.id == state.current_model,
            ));
        }
    }
    if !state.current_model.is_empty() && !rows.iter().any(|row| row.active) {
        rows.push(option(&state.current_model, &state.current_model, "Custom", true));
    }
    rows
}

pub(super) fn effort_options(state: &AppState) -> Vec<PickerOption> {
    let models = Models::new(state);
    if let Some(group) = models.base.and_then(|base| models.groups.get(base)) {
        return group
            .iter()
            .map(|v| option(&v.effort, &v.effort, "", v.effort == models.effort))
            .collect();
    }
    let model = models.live.iter().find(|model| model.id == state.current_model);
    let fallback = match state.backend {
        BackendKind::Agy | BackendKind::Claude => &["low", "medium", "high", "max"][..],
        BackendKind::Codex => &["low", "medium", "high"][..],
        BackendKind::Local => &[],
    };
    let supported = model
        .map(|model| model.efforts.iter().map(String::as_str).collect::<Vec<_>>())
        .unwrap_or_default();
    let levels: Vec<_> = if !supported.is_empty() {
        supported
    } else if models.groups.is_empty() {
        fallback.to_vec()
    } else {
        Vec::new()
    };
    let active = levels
        .iter()
        .position(|level| level.eq_ignore_ascii_case(&models.effort))
        .unwrap_or(levels.len().saturating_sub(1) / 2);
    levels.into_iter().enumerate().map(|(i, level)| option(level, level, "", i == active)).collect()
}

pub(super) fn effort_selection(
    state: &AppState,
    effort: &PickerOption,
) -> (PickerKind, PickerOption) {
    let models = Models::new(state);
    let variant = models
        .base
        .and_then(|base| models.groups.get(base))
        .and_then(|group| group.iter().find(|v| v.effort == effort.id));
    if let Some(variant) = variant {
        let label = models
            .live
            .iter()
            .find(|model| model.id == variant.id)
            .and_then(|model| self::variant(&model.id, &model.name))
            .map_or(variant.id, |(_, label, _)| label);
        (PickerKind::Model, option(variant.id, label, "", false))
    } else {
        (PickerKind::Effort, effort.clone())
    }
}

pub(super) fn mode_options(state: &AppState) -> Vec<PickerOption> {
    let order: &[&[&str]] = match state.backend {
        BackendKind::Agy | BackendKind::Claude => &[
            &["auto", "code"],
            &["manual", "default", "ask"],
            &["accept-edits", "acceptEdits"],
            &["plan"],
        ],
        BackendKind::Codex => &[
            &["suggest", "read-only"],
            &["auto-edit", "workspace-write"],
            &["full-auto", "danger-full-access"],
        ],
        BackendKind::Local => &[&["code", "coder-verify"], &["chat"]],
    };
    let mut rows: Vec<_> = state
        .modes
        .iter()
        .map(|m| option(&m.id, &m.name, &m.description, m.id == state.current_mode))
        .collect();
    rows.sort_by_key(|row| {
        order.iter().position(|ids| ids.contains(&row.id.as_str())).unwrap_or(order.len())
    });
    rows
}
