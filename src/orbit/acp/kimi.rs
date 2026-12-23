//! Kimi Code's models and thinking levels (`kimi acp`, `kimi provider list`).

use super::ModelOption;
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::time::Duration;
use tokio::process::Command;

/// What new sessions start with if the account has it (Plus members and above).
pub const DEFAULT_MODEL: &str = "kimi-code/k3.2-flash";
/// Shown until the CLI reports its own list.
pub const MODELS: &[(&str, &str)] = &[
    (DEFAULT_MODEL, "K3.2 Flash"),
    ("kimi-code/k3.1-pro", "K3.1 Pro"),
    ("kimi-code/k3.1-pro-highspeed", "K3.1 Pro Highspeed"),
    ("kimi-code/k3", "K3"),
    ("kimi-code/kimi-for-coding", "K2.8 Preview"),
];
pub const MODEL_IDS: &[&str] = &[DEFAULT_MODEL, "kimi-code/k3.1-pro", "kimi-code/k3.1-pro-highspeed", "kimi-code/k3"];
pub const EFFORTS: [&str; 3] = ["low", "high", "max"];

pub fn default_models() -> Vec<ModelOption> {
    MODELS
        .iter()
        .map(|&(id, name)| ModelOption {
            id: id.to_owned(),
            name: name.to_owned(),
            efforts: EFFORTS.map(str::to_owned).to_vec(),
            ..Default::default()
        })
        .collect()
}

/// The account's models with their thinking levels, read without opening a session.
pub async fn models(bin: &str) -> Result<Vec<ModelOption>> {
    let run = Command::new(bin).args(["provider", "list", "--json"]).kill_on_drop(true).output();
    let output = tokio::time::timeout(Duration::from_secs(20), run).await??;
    ensure!(output.status.success(), "kimi provider list exited with {}", output.status);
    parse_catalog(&output.stdout)
}

/// Takes nothing but the models: the same output holds the providers' keys.
fn parse_catalog(json: &[u8]) -> Result<Vec<ModelOption>> {
    let catalog: Value = serde_json::from_slice(json)?;
    let models = catalog["models"].as_object().context("missing Kimi models")?;
    let mut models: Vec<_> = models
        .iter()
        .map(|(id, row)| ModelOption {
            id: id.clone(),
            name: row["displayName"].as_str().unwrap_or(id).to_owned(),
            efforts: strings(&row["supportEfforts"]),
            images: row["capabilities"].as_array().map(|all| all.iter().any(|c| c == "image_in")),
            ..Default::default()
        })
        .collect();
    models.sort_by_key(|model| model.id != DEFAULT_MODEL);
    Ok(models)
}

fn strings(list: &Value) -> Vec<String> {
    list.as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).collect()
}

/// The models and the current one from a session's `configOptions`. Thinking levels are only told
/// for the current model.
pub(super) fn config_models(result: &Value) -> (Vec<ModelOption>, Option<String>) {
    let option = |category: &str| {
        result["configOptions"].as_array().into_iter().flatten().find(|option| option["category"] == category)
    };
    let Some(model) = option("model") else {
        return (Vec::new(), None);
    };
    let current = model["currentValue"].as_str().map(str::to_owned);
    let levels: Vec<_> = option("thought_level")
        .and_then(|option| option["options"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|level| level["value"].as_str().map(str::to_owned))
        .collect();
    // A model that can only think or not also lists the level left over from the last model.
    let switch = levels.iter().any(|level| level == "on" || level == "off");
    let models = model["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let id = row["value"].as_str()?;
            Some(ModelOption {
                id: id.to_owned(),
                name: row["name"].as_str().unwrap_or(id).to_owned(),
                description: row["description"].as_str().unwrap_or_default().to_owned(),
                efforts: if !switch && current.as_deref() == Some(id) { levels.clone() } else { Vec::new() },
                ..Default::default()
            })
        })
        .collect();
    (models, current)
}

/// The model a new session gets: `wanted` if the account has it, else [`DEFAULT_MODEL`]. `None`
/// leaves Kimi's own choice.
pub fn session_model(live: &[ModelOption], wanted: Option<&str>) -> Option<String> {
    let find = |id: &str| live.iter().find(|model| model.id.eq_ignore_ascii_case(id)).map(|model| model.id.clone());
    wanted
        .map(str::trim)
        // Settings used to offer the direct API's names (`kimi-k3.1-pro`).
        .and_then(|id| find(id).or_else(|| find(&format!("kimi-code/{}", id.strip_prefix("kimi-").unwrap_or(id)))))
        .or_else(|| find(DEFAULT_MODEL))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn session(current: &str, levels: &[&str]) -> Value {
        json!({ "configOptions": [
            { "id": "model", "category": "model", "currentValue": current, "options": [
                { "value": "kimi-code/k3.1-pro", "name": "K3.1 Pro" }, { "value": DEFAULT_MODEL, "name": "K3.2 Flash" }] },
            { "id": "thinking", "category": "thought_level", "currentValue": levels[0],
              "options": levels.iter().map(|l| json!({ "value": l })).collect::<Vec<_>>() },
        ] })
    }

    #[test]
    fn a_session_tells_its_models_and_the_current_ones_levels() {
        let (models, current) = config_models(&session(DEFAULT_MODEL, &["low", "high", "max"]));
        assert_eq!(current.as_deref(), Some(DEFAULT_MODEL));
        assert_eq!((models[1].name.as_str(), models[1].efforts.as_slice()), ("K3.2 Flash", &EFFORTS.map(str::to_owned)[..]));
        assert!(models[0].efforts.is_empty());
        let (models, _) = config_models(&session(DEFAULT_MODEL, &["on", "low"]));
        assert!(models[1].efforts.is_empty());
        assert!(config_models(&json!({})).0.is_empty());
    }

    #[test]
    fn the_catalog_gives_every_models_levels() {
        let catalog = json!({ "providers": { "p": { "apiKey": "secret" } }, "models": {
            "kimi-code/k2": { "displayName": "K2", "capabilities": ["thinking"] },
            "kimi-code/k3.2-flash": { "displayName": "K3.2 Flash", "supportEfforts": EFFORTS, "capabilities": ["image_in"] },
        } });
        let models = parse_catalog(catalog.to_string().as_bytes()).unwrap();
        assert_eq!((models[0].id.as_str(), models[0].images), (DEFAULT_MODEL, Some(true)));
        assert_eq!(models[0].efforts, EFFORTS);
        assert!(models[1].efforts.is_empty() && models[1].images == Some(false));
        assert!(!format!("{models:?}").contains("secret"));
        assert!(parse_catalog(b"{}").is_err());
    }

    #[test]
    fn new_sessions_get_flash_unless_told_otherwise() {
        let live = default_models();
        assert_eq!(session_model(&live, None).as_deref(), Some(DEFAULT_MODEL));
        assert_eq!(session_model(&live, Some("kimi-k3.1-pro")).as_deref(), Some("kimi-code/k3.1-pro"));
        assert_eq!(session_model(&live, Some("kimi-k2.5")).as_deref(), Some(DEFAULT_MODEL));
        assert_eq!(session_model(&live[1..], None), None);
    }
}
