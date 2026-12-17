//! Agent questions. Claude's multiple-choice `AskUserQuestion` tool arrives as a permission
//! request and is answered by allowing it with `answers` added to its input (as
//! `agy-pocket/bridge/server.mjs` does). Antigravity's `ask_question` is a permission request
//! whose options are the answers.

use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::acp::PermissionRequest;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Question {
    pub question: String,
    pub header: Option<String>,
    pub options: Vec<Choice>,
    #[serde(rename = "multiSelect")]
    pub multi_select: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Choice {
    pub label: String,
    pub description: Option<String>,
}

/// Question text and the labels picked for it.
pub type Answers = Vec<(String, Vec<String>)>;

impl Question {
    fn accepts(&self, labels: &[String]) -> bool {
        if labels.is_empty() || (!self.multi_select && labels.len() != 1) {
            return false;
        }
        let offered = |label: &str| !label.trim().is_empty() && self.options.iter().any(|o| o.label == label);
        if labels.iter().all(|label| offered(label)) {
            return true;
        }
        // Orbit sends multi-select as one string. A label can itself contain ", ",
        // so match whole offered labels at each possible boundary instead of splitting.
        if !self.multi_select || labels.len() != 1 { return false; }
        let joined = &labels[0];
        let mut starts = std::collections::BTreeSet::from([0]);
        while let Some(start) = starts.pop_first() {
            let rest = &joined[start..];
            if offered(rest) { return true; }
            for option in &self.options {
                if !option.label.trim().is_empty()
                    && let Some(next) = rest.strip_prefix(&option.label).and_then(|s| s.strip_prefix(", "))
                {
                    starts.insert(joined.len() - next.len());
                }
            }
        }
        false
    }
}

pub(super) fn valid_answers(questions: &[Question], picks: &Answers) -> bool {
    !questions.is_empty() && picks.len() == questions.len() && questions.iter().all(|q| {
        let mut answers = picks.iter().filter(|(name, _)| *name == q.question);
        answers.next().is_some_and(|(_, labels)| q.accepts(labels)) && answers.next().is_none()
    })
}

/// The questions of a request that is answered with `answers`; empty for anything else.
pub fn questions(req: &PermissionRequest) -> Vec<Question> {
    if !matches!(req.title.as_str(), "AskUserQuestion" | CLAUDE_TITLE) {
        return Vec::new();
    }
    serde_json::from_str::<Value>(&req.raw_input)
        .ok()
        .and_then(|v| serde_json::from_value(v.get("questions")?.clone()).ok())
        .unwrap_or_default()
}

/// The title Orbit's bridge gives Claude's questions.
pub const CLAUDE_TITLE: &str = "Claude has a question";

/// Whether the request's own options are the answers (Antigravity's `ask_question`).
pub fn is_choice(req: &PermissionRequest) -> bool {
    req.title.eq_ignore_ascii_case("ask_question")
}

/// `raw_input` with the answers added: labels joined by ", " (`AskUserQuestion`'s format).
pub fn answered_input(raw_input: &str, answers: &[(String, Vec<String>)]) -> String {
    let mut input: Value = serde_json::from_str(raw_input).unwrap_or_else(|_| json!({}));
    let map: Map<String, Value> =
        answers.iter().map(|(q, labels)| (q.clone(), Value::String(labels.join(", ")))).collect();
    if let Some(object) = input.as_object_mut() {
        object.insert("answers".to_owned(), Value::Object(map));
    }
    input.to_string()
}

/// Adds the fields Orbit reads for a question card to a `permission` message of the phone link.
pub fn describe(req: &PermissionRequest, permission: &mut Value) {
    if questions(req).is_empty() {
        return;
    }
    if let Ok(input) = serde_json::from_str::<Value>(&req.raw_input) {
        permission["kind"] = json!("question");
        permission["questions"] = input["questions"].clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orbit::acp::ToolCallKind;

    fn request(title: &str) -> PermissionRequest {
        PermissionRequest {
            card_id: PermissionRequest::next_card_id(),
            rpc_id: json!("r"),
            session_id: String::new(),
            tool_call_id: title.to_owned(),
            title: title.to_owned(),
            kind: ToolCallKind::Other,
            summary: String::new(),
            raw_input: r#"{"questions":[{"question":"Which?","multiSelect":true,"options":[{"label":"A"}]}]}"#.to_owned(),
            options: Vec::new(),
        }
    }

    #[test]
    fn only_offered_answers_are_accepted_locally_and_from_orbit() {
        let mut qs = questions(&request("AskUserQuestion"));
        qs[0].options.push(Choice { label: "B, C".into(), ..Choice::default() });
        let answer = |labels: &[&str]| vec![("Which?".into(), labels.iter().map(|s| s.to_string()).collect())];
        assert!(valid_answers(&qs, &answer(&["A", "B, C"])));
        assert!(valid_answers(&qs, &answer(&["A, B, C"])));
        assert!(!valid_answers(&qs, &answer(&["A, B"])));
        assert!(!valid_answers(&qs, &answer(&["other"])));
        assert!(!valid_answers(&qs, &answer(&[])));
        qs[0].multi_select = false;
        assert!(valid_answers(&qs, &answer(&["B, C"])));
        assert!(!valid_answers(&qs, &answer(&["A, B, C"])));
        assert!(!valid_answers(&qs, &answer(&["A", "B, C"])));
    }

    #[test]
    fn parses_and_answers() {
        let req = request("AskUserQuestion");
        let q = questions(&req);
        assert!(q[0].multi_select && q[0].options[0].label == "A");
        assert!(questions(&request("Bash")).is_empty());
        let input = answered_input(&req.raw_input, &[("Which?".into(), vec!["A".into(), "B".into()])]);
        let input: Value = serde_json::from_str(&input).unwrap();
        assert_eq!(input["answers"]["Which?"], "A, B");
        assert!(input["questions"].is_array());
    }
}
