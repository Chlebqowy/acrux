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
    let availability = state.and_then(|s| s.availability(backend));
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
    let id = config
        .default_model_for(backend)
        .filter(|m| match backend {
            BackendKind::Agy => !crate::orbit::backend::is_legacy_agy_model(m),
            BackendKind::Codex => !crate::orbit::backend::is_unsupported_codex_model(m),
            _ => true,
        });
    let id = match (backend, id.as_deref()) {
        (BackendKind::Claude, Some(m)) => crate::orbit::backend::resolve_claude_model(m),
        (_, Some(m)) => m,
        (_, None) => options[0].0,
    };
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
        restricted: false,
    }
}

fn model_option(
    id: &str,
    label: &str,
    description: &str,
    active: bool,
    restricted: bool,
) -> PickerOption {
    PickerOption {
        id: id.to_owned(),
        label: label.to_owned(),
        description: description.to_owned(),
        active,
        restricted,
    }
}

fn fallback(backend: BackendKind) -> &'static [(&'static str, &'static str)] {
    match backend {
        BackendKind::Agy => crate::orbit::backend::AGY_MODELS,
        BackendKind::Claude => crate::orbit::backend::CLAUDE_MODELS,
        BackendKind::Codex => crate::orbit::backend::CODEX_MODELS,
        BackendKind::Kimi => crate::ui::tos::ApiProvider::Kimi.preset_models(),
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
                let restricted = id == "claude-mythos-5-2"
                    || label.to_ascii_lowercase().contains("verified organizations only");
                model_option(id, label, id, current, restricted)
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
            rows.push(model_option(
                choice.id,
                label,
                &description,
                models.base == Some(base),
                model.restricted,
            ));
        } else if !models.groups.contains_key(model.id.as_str()) && seen.insert(&model.id) {
            let label = if model.name.is_empty() { &model.id } else { &model.name };
            rows.push(model_option(
                &model.id,
                label,
                &model.description,
                model.id == state.current_model,
                model.restricted,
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
        BackendKind::Agy | BackendKind::Claude => &["low", "medium", "high", "xhigh", "max"][..],
        BackendKind::Codex => &["low", "medium", "high"][..],
        BackendKind::Kimi | BackendKind::Local => &[],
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
        BackendKind::Kimi => &[&["chat"]],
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orbit::backend::{
        AGY_DEFAULT_MODEL, AGY_MODELS, CLAUDE_DEFAULT_MODEL, CLAUDE_MODELS, CODEX_DEFAULT_MODEL,
        CODEX_MODELS, agy_default_models, claude_default_models, codex_default_models,
        merge_claude_live_models, resolve_claude_model,
    };

    fn codex_state(current_model: &str, live: Vec<ModelOption>) -> AppState {
        let mut state = AppState::new(".".into(), AppConfig::default());
        state.backend = BackendKind::Codex;
        state.connection = ConnectionState::Connected;
        state.session_id = Some("codex-live".into());
        state.current_model = current_model.into();
        state.models = live;
        state
    }

    #[test]
    fn default_models_are_up_to_date() {
        assert_eq!(AGY_DEFAULT_MODEL, "gemini-4-neon");
        assert_eq!(AGY_MODELS[0], ("gemini-4-neon", "Gemini 4 Neon"));
        assert_eq!(CODEX_DEFAULT_MODEL, "gpt-6.2-sol");
        assert_eq!(CODEX_MODELS[0], ("gpt-6.2-sol", "GPT-6.2 Sol"));
        assert_eq!(CLAUDE_DEFAULT_MODEL, "claude-sonnet-5-5");
        assert_eq!(CLAUDE_MODELS[0], ("claude-sonnet-5-5", "Sonnet (latest)"));
        assert_eq!(claude_default_models()[0].id, "claude-sonnet-5-5");

        let state = AppState::new(".".into(), AppConfig::default());
        assert_eq!(state.current_model, "gemini-4-neon");
        let agy_pairs: Vec<(&str, &str)> = state.models.iter().map(|m| (m.id.as_str(), m.name.as_str())).collect();
        let expected_models = agy_default_models();
        let expected_agy: Vec<(&str, &str)> =
            expected_models.iter().map(|m| (m.id.as_str(), m.name.as_str())).collect();
        assert_eq!(agy_pairs, expected_agy);

        let cfg = AppConfig::default();
        assert_eq!(agent_caption(&cfg, None, BackendKind::Agy), "Gemini 4 Neon");
        assert_eq!(agent_caption(&cfg, None, BackendKind::Codex), "GPT-6.2 Sol");
        assert_eq!(agent_caption(&cfg, None, BackendKind::Claude), "Sonnet");
    }

    #[test]
    fn codex_models_match_mobile_modern_list_without_unsupported_legacy() {
        let expected: Vec<(&str, &str)> = vec![
            ("gpt-6.2-sol", "GPT-6.2 Sol"),
            ("gpt-6.2-astra", "GPT-6.2 Astra"),
            ("gpt-6.1-terra", "GPT-6.1 Terra"),
            ("default", "Codex default"),
        ];
        assert_eq!(CODEX_MODELS, expected.as_slice());

        let live = codex_default_models();
        let pairs: Vec<(&str, &str)> = live.iter().map(|m| (m.id.as_str(), m.name.as_str())).collect();
        assert_eq!(pairs, expected);

        for legacy in ["o4-mini", "o3", "gpt-5-codex"] {
            assert!(!live.iter().any(|m| m.id == legacy), "unsupported model {legacy} should be removed");
            assert!(!fallback(BackendKind::Codex).iter().any(|&(id, _)| id == legacy));
        }
    }

    #[test]
    fn codex_model_options_and_caption_default_and_modern_selection() {
        let state = codex_state(CODEX_DEFAULT_MODEL, codex_default_models());
        let opts = model_options(&state);
        assert_eq!(opts.len(), 4);
        assert!(opts[0].active && opts[0].id == "gpt-6.2-sol" && opts[0].label == "GPT-6.2 Sol");
        assert_eq!(agent_caption(&AppConfig::default(), Some(&state), BackendKind::Codex), "GPT-6.2 Sol");

        let selected = codex_state("default", codex_default_models());
        let opts = model_options(&selected);
        assert!(opts.iter().any(|o| o.id == "default" && o.active));
        assert_eq!(agent_caption(&AppConfig::default(), Some(&selected), BackendKind::Codex), "Codex default");

        let mut legacy_cfg = AppConfig::default();
        legacy_cfg.default_models.insert("codex".into(), "o4-mini".into());
        assert_eq!(agent_caption(&legacy_cfg, None, BackendKind::Codex), "GPT-6.2 Sol");
    }

    #[test]
    fn agy_fallback_models_are_gemini_4_and_ignore_legacy_config() {
        assert_eq!(AGY_MODELS[0], ("gemini-4-neon", "Gemini 4 Neon"));
        assert_eq!(AGY_MODELS[1], ("gemini-4-carbon", "Gemini 4 Carbon"));
        assert_eq!(AGY_MODELS[2], ("gemini-4-hydrogen", "Gemini 4 Hydrogen"));
        for &(id, _) in AGY_MODELS {
            assert!(
                !crate::orbit::backend::is_legacy_agy_model(id),
                "fallback AGY_MODELS should not contain legacy model {id}"
            );
        }

        let mut legacy_cfg = AppConfig::default();
        legacy_cfg.default_models.insert("agy".into(), "gemini-2.5-pro".into());
        assert_eq!(agent_caption(&legacy_cfg, None, BackendKind::Agy), "Gemini 4 Neon");
        legacy_cfg.default_models.insert("agy".into(), "gemini-3-flash".into());
        assert_eq!(agent_caption(&legacy_cfg, None, BackendKind::Agy), "Gemini 4 Neon");

        let live = vec![
            ModelOption { id: "gemini-4-carbon-low".into(), name: "Gemini 4 Carbon (Low)".into(), ..Default::default() },
            ModelOption { id: "gemini-4-carbon-medium".into(), name: "Gemini 4 Carbon (Medium)".into(), ..Default::default() },
            ModelOption { id: "gemini-4-carbon-high".into(), name: "Gemini 4 Carbon (High)".into(), ..Default::default() },
        ];
        assert_eq!(
            crate::orbit::backend::resolve_live_model_id(&live, "gemini-4-carbon", "high"),
            "gemini-4-carbon-high"
        );
        assert_eq!(
            crate::orbit::backend::resolve_live_model_id(&live, "gemini-4-carbon", "max"),
            "gemini-4-carbon-medium"
        );
    }

    #[test]
    fn codex_efforts_match_mobile() {
        let state = codex_state(CODEX_DEFAULT_MODEL, codex_default_models());
        let efforts: Vec<String> = effort_options(&state).into_iter().map(|o| o.id).collect();
        assert_eq!(efforts, ["low", "medium", "high"]);
    }

    #[test]
    fn claude_aliases_resolve_to_latest_and_catalog_lists_all_available() {
        assert_eq!(resolve_claude_model("opus"), "claude-opus-5-5");
        assert_eq!(resolve_claude_model("claude-opus"), "claude-opus-5-5");
        assert_eq!(resolve_claude_model("Sonnet"), "claude-sonnet-5-5");
        assert_eq!(resolve_claude_model("haiku"), "claude-haiku-5-5");
        assert_eq!(resolve_claude_model("fable"), "claude-fable-5-2");
        assert_eq!(resolve_claude_model("mythos"), "claude-mythos-5-2");
        assert_eq!(resolve_claude_model("claude-opus-4-8"), "claude-opus-4-8");
        assert_eq!(resolve_claude_model("default"), "default");

        let defaults = claude_default_models();
        for expected in [
            "claude-sonnet-5-5",
            "claude-opus-5-5",
            "claude-haiku-5-5",
            "claude-fable-5-2",
            "claude-mythos-5-2",
            "claude-fable-5-1",
            "claude-fable-5",
            "claude-opus-5",
            "claude-sonnet-5",
            "claude-opus-4-8",
            "claude-opus-4-7",
            "claude-opus-4-6",
            "claude-sonnet-4-6",
            "claude-haiku-4-5-20251001",
        ] {
            assert!(defaults.iter().any(|m| m.id == expected), "missing Claude model {expected}");
            assert!(CLAUDE_MODELS.iter().any(|&(id, _)| id == expected), "missing CLAUDE_MODELS entry {expected}");
        }

        let opus55 = defaults.iter().find(|m| m.id == "claude-opus-5-5").unwrap();
        assert_eq!(opus55.efforts, ["low", "medium", "high", "xhigh", "max"]);

        let mut alias_cfg = AppConfig::default();
        alias_cfg.default_models.insert("claude".into(), "opus".into());
        assert_eq!(agent_caption(&alias_cfg, None, BackendKind::Claude), "Opus");

        let live = vec![
            serde_json::json!({
                "value": "default",
                "resolvedModel": "claude-opus-5-5",
                "displayName": "Default (recommended)",
                "description": "Opus 5.5",
                "supportedEffortLevels": ["low", "medium", "high", "xhigh", "max"]
            }),
            serde_json::json!({
                "value": "opus",
                "resolvedModel": "claude-opus-5-5",
                "displayName": "Opus 5.5",
                "description": "Complex work",
                "supportedEffortLevels": ["low", "medium", "high", "xhigh", "max"]
            }),
            serde_json::json!({
                "value": "sonnet",
                "resolvedModel": "claude-sonnet-6-0",
                "displayName": "Sonnet 6.0",
                "description": "Future release",
                "supportedEffortLevels": ["low", "high"]
            }),
        ];
        let merged = merge_claude_live_models(&live);
        assert!(!merged.iter().any(|m| m.id == "opus"), "bare opus alias should not duplicate Opus (latest)");
        assert!(merged.iter().any(|m| m.id == "default"));
        assert!(merged.iter().any(|m| m.id == "claude-sonnet-6-0"));

        let mythos = defaults.iter().find(|m| m.id == "claude-mythos-5-2").unwrap();
        assert!(mythos.restricted);

        let api = vec![
            ModelOption {
                id: "claude-sonnet-5-5".into(),
                name: "Duplicate from API".into(),
                description: "Models API".into(),
                ..Default::default()
            },
            ModelOption {
                id: "claude-api-preview-1".into(),
                name: "Claude API Preview 1".into(),
                description: "Models API".into(),
                ..Default::default()
            },
        ];
        let with_api = crate::orbit::backend::merge_claude_models(&api, &live);
        let preview_pos = with_api.iter().position(|m| m.id == "claude-api-preview-1").unwrap();
        let live_pos = with_api.iter().position(|m| m.id == "default").unwrap();
        assert!(preview_pos < live_pos, "API models should appear before live CLI extras");
        assert_eq!(
            with_api.iter().filter(|m| m.id == "claude-sonnet-5-5").count(),
            1,
            "defaults should win deduplication over API duplicates"
        );
    }
}
