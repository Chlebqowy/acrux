//! Mouse, keyboard and recent-file actions converge here. Commit one request
//! after drawing, so navigation cannot invalidate the rows being visited.
use super::{CreateKind, FileAction, FileManagerState, leaf_name};
use crate::ui::{editor::is_previewable, file_manager::open_in_editor_by_default};

#[derive(Default)]
pub(super) enum Request {
    #[default]
    None,
    Browse(String),
    Refresh,
    Up,
    Home,
    Create(CreateKind, String),
    Editor(String),
    Preview(String),
    Link(String),
    Pin(String),
    External(String),
    Terminal(String),
    Trash(String),
}

impl Request {
    pub fn open(path: &str) -> Self {
        if is_previewable(path) {
            Self::Preview(path.into())
        } else if open_in_editor_by_default(path) {
            Self::Editor(path.into())
        } else {
            Self::External(path.into())
        }
    }

    // Preserve the established priority when two input sources fire in one pass.
    fn priority(&self) -> u8 {
        match self {
            Self::None => 0,
            Self::Browse(_) => 1,
            Self::Refresh => 2,
            Self::Up => 3,
            Self::Home => 4,
            Self::Create(..) => 5,
            Self::Editor(_) => 6,
            Self::Preview(_) => 7,
            Self::Link(_) => 8,
            Self::Pin(_) => 9,
            Self::External(_) => 10,
            Self::Terminal(_) => 11,
            Self::Trash(_) => 12,
        }
    }

    pub fn queue(&mut self, next: Self) {
        if next.priority() >= self.priority() {
            *self = next;
        }
    }

    pub fn apply(self, fm: &mut FileManagerState) -> Option<FileAction> {
        let action = match self {
            Self::None => return None,
            Self::Browse(dir) => {
                fm.browse_str(&dir);
                return None;
            }
            Self::Refresh => {
                fm.refresh();
                return None;
            }
            Self::Up => {
                fm.go_up();
                return None;
            }
            Self::Home => {
                fm.go_home();
                return None;
            }
            Self::Create(kind, name) => {
                let result = fm.create_item(kind, &name);
                if fm.remote.is_some() && result.is_ok() {
                    return None; // The peer reports completion through poll().
                }
                return Some(report(
                    fm,
                    result.map(|path| {
                        let what = if kind == CreateKind::File {
                            "Created file"
                        } else {
                            "Created folder"
                        };
                        format!("{what} {}", leaf_name(&path.to_string_lossy()))
                    }),
                ));
            }
            Self::Trash(path) => {
                let result = fm.trash_item(&path);
                return Some(report(fm, result));
            }
            Self::Terminal(path) => FileAction::OpenTerminal(path.into()),
            Self::External(path) => FileAction::OpenExternal(path.into()),
            Self::Link(path) => FileAction::LinkToChat(path),
            Self::Pin(path) => FileAction::Pin(path.into()),
            Self::Preview(path) => FileAction::OpenPreview(path.into()),
            Self::Editor(path) => FileAction::OpenEditor(path.into()),
        };
        fm.confirm_trash = None;
        Some(action)
    }
}

fn report(fm: &mut FileManagerState, result: Result<String, String>) -> FileAction {
    FileAction::Toast(result.unwrap_or_else(|error| {
        fm.dir_error.clone_from(&error);
        error
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opening_a_file_uses_one_policy_and_respects_simultaneous_input() {
        let mut pending = Request::open("notes.md");
        assert!(matches!(pending, Request::Preview(_)));
        pending.queue(Request::Refresh);
        assert!(matches!(pending, Request::Preview(_)));
        assert!(matches!(Request::open("app.rs"), Request::Editor(_)));
        assert!(matches!(Request::open("photo.png"), Request::External(_)));
    }
}
