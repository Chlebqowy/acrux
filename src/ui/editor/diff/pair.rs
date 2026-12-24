use super::super::resolve_beside;
use super::{DiffState, leaf_name};
use serde_json::{Value, json};

impl DiffState {
    pub(crate) fn pair_request(&mut self, open: &str, cwd: &str, draft: &str) -> Value {
        let mut labels = [String::new(), String::new()];
        let sides = [0, 1].map(|i| {
            let path = self.paths[i].trim();
            let rev = self.revisions[i].trim();
            let full = if path.is_empty() {
                if rev.is_empty() { String::new() } else { open.to_owned() }
            } else {
                resolve_beside(open, path)
            };
            let name = leaf_name(&full);
            labels[i] = if full.is_empty() {
                "Draft".into()
            } else if rev.is_empty() {
                name.to_owned()
            } else {
                format!("{name} @ {rev}")
            };
            json!({"path":full,"rev":rev})
        });
        self.compare_error = None;
        self.pending_pair = Some((labels, draft.to_owned()));
        json!({"type":"file:compare","cwd":cwd,"sides":sides})
    }

    pub(crate) fn apply_pair(&mut self, reply: &Value) -> Result<(), String> {
        let Some(([left, right], draft)) = self.pending_pair.take() else { return Ok(()) };
        let texts =
            reply["texts"].as_array().filter(|a| a.len() == 2).ok_or("Missing comparison data")?;
        let read = |v: &Value| {
            if v.is_null() {
                Ok(draft.clone())
            } else {
                v.as_str()
                    .filter(|s| !s.contains('\0'))
                    .map(|s| s.replace("\r\n", "\n"))
                    .ok_or("Invalid comparison text")
            }
        };
        self.set_commit_diff(left, right, read(&texts[0])?, read(&texts[1])?);
        self.picker_open = false;
        Ok(())
    }
}

#[test]
fn choose_each_side_without_changing_the_open_file() {
    let mut diff = DiffState::default();
    diff.paths[0] = "old.rs".into();
    diff.revisions[0] = "HEAD~1".into();
    diff.revisions[1] = "main".into();
    let msg = diff.pair_request("/repo/new.rs", "/repo", "unsaved");
    assert_eq!(msg["sides"][0], json!({"path":"/repo/old.rs", "rev":"HEAD~1"}));
    assert_eq!(msg["sides"][1], json!({"path":"/repo/new.rs", "rev":"main"}));
    diff.apply_pair(&json!({"texts":["a\r\n","b"]})).unwrap();
    assert_eq!(diff.commit_old.as_deref(), Some("a\n"));
    assert_eq!(diff.commit_new.as_deref(), Some("b"));
    diff.revisions = Default::default();
    let msg = diff.pair_request("/repo/new.rs", "/repo", "unsaved");
    assert_eq!(msg["sides"][1]["path"], "");
    diff.apply_pair(&json!({"texts":["disk",null]})).unwrap();
    assert_eq!(diff.commit_new.as_deref(), Some("unsaved"));
}
