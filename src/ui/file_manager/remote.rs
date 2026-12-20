//! The file manager on the linked computer: the same listing, create and trash, as bridge
//! messages whose replies arrive later.

use std::path::PathBuf;

use serde_json::{Value, json};

use super::{CreateKind, DirEntry, FileManagerState};
use crate::orbit::remote::link::{PeerLink, Reply};
use crate::ui::editor::highlight::leaf_name;

#[derive(Debug, Clone)]
pub(super) struct Pending {
    reply: Reply,
    /// The entry to select once the folder is listed.
    select: Option<String>,
}

impl FileManagerState {
    /// A browser of `link`'s disk, showing `target` (relative to `dir`; `dir` itself when empty).
    pub fn linked(link: PeerLink, dir: &str, target: &str) -> Self {
        let mut state = Self::demo();
        state.demo = false;
        state.remote = Some(link);
        state.cwd = PathBuf::from(dir);
        state.path_input = dir.to_owned();
        state.parent = None;
        state.home = None;
        state.dirs.clear();
        state.files.clear();
        state.list(target, None);
        state
    }

    pub fn loading(&self) -> bool {
        !self.pending.is_empty()
    }

    fn send(&mut self, message: Value, select: Option<String>) {
        let Some(link) = &self.remote else { return };
        let reply = link.request(message);
        self.pending.push(Pending { reply, select });
    }

    pub(super) fn list(&mut self, path: &str, select: Option<&str>) {
        self.confirm_trash = None;
        self.dir_error.clear();
        let base = self.cwd.to_string_lossy().into_owned();
        self.send(
            json!({ "type": "fs:list_dirs", "path": path, "baseCwd": base, "includeFiles": true }),
            select.map(str::to_owned),
        );
    }

    pub(super) fn create_remote(&mut self, kind: CreateKind, name: &str) {
        let dir = self.cwd.to_string_lossy().into_owned();
        let kind = if kind == CreateKind::Dir { "dir" } else { "file" };
        self.creating = None;
        self.new_name.clear();
        self.send(json!({ "type": "fs:create", "dir": dir, "name": name, "kind": kind }), Some(name.to_owned()));
    }

    pub(super) fn trash_remote(&mut self, path: &str) -> String {
        self.send(json!({ "type": "file:trash", "path": path }), None);
        format!("Moving {} to the trash on the other computer", leaf_name(path))
    }

    /// Takes in what has arrived; returns a message to toast.
    pub fn poll(&mut self) -> Option<String> {
        let mut toast = None;
        let mut at = 0;
        while at < self.pending.len() {
            let Some(result) = self.pending[at].reply.take() else {
                at += 1;
                continue;
            };
            let select = self.pending.remove(at).select;
            match result {
                Ok(reply) if reply["type"] == "fs:dirs" => self.apply_listing(&reply, select.as_deref()),
                Ok(reply) => {
                    let done = if reply["type"] == "file:trashed" { "Moved to the trash" } else { "Created" };
                    toast = Some(done.to_owned());
                    let cwd = self.cwd.to_string_lossy().into_owned();
                    self.list(&cwd, select.as_deref());
                }
                Err(error) => self.dir_error = error,
            }
        }
        toast
    }

    fn apply_listing(&mut self, reply: &Value, select: Option<&str>) {
        if let Some(error) = reply["error"].as_str() {
            self.dir_error = error.to_owned();
            return;
        }
        let rules = crate::filename_colors::remember(self.remote.as_ref().map_or("", PeerLink::url), reply);
        let entries = |key: &str, is_dir: bool| {
            reply[key].as_array().into_iter().flatten().filter_map(|entry| {
                let name = entry["name"].as_str()?.to_owned();
                let kind = if entry["link"] == true { "ln" } else if is_dir { "di" } else if entry["exec"] == true { "ex" } else { "fi" };
                let ls_style = super::ls_colors::virtual_entry(&rules, &name, kind);
                Some(DirEntry { name, path: entry["path"].as_str()?.to_owned(), ls_style })
            }).collect()
        };
        let cwd = reply["cwd"].as_str().unwrap_or_default();
        self.cwd = PathBuf::from(cwd);
        self.path_input = cwd.to_owned();
        self.parent = reply["parent"].as_str().map(PathBuf::from);
        self.home = reply["home"].as_str().map(PathBuf::from);
        self.dirs = entries("dirs", true);
        self.files = entries("files", false);
        self.selected_idx = 0;
        self.restore_selection(select);
    }
}
