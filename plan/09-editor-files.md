# 09 Editor and file manager

Read: `src/ui/editor/view.rs` (toolbar at the top, focused line around 886), `EditorMode` in `src/ui/editor/mod.rs`,
`src/ui/file_manager/view.rs`.

1. "Make the focused line not offset the text more than usual". Probably the editor's focused line
   (`paint_selected_line`, `src/ui/fx/selected_line.rs`); it's also used in the hex editor and file manager.
2. Term mode in the editor: Vis / View / Hex / Term, as in `agy-pocket/android-egui/src/editor.rs`. Acrux can
   already open a terminal editor in its own tab (`src/ui/terminal/editor.rs`). Do part 04 first. [agy d18fee3f]
3. Highlight the file that is open in the editor, as Orbit's Files does. Suggested by an agent's comparison, not by
   the user, so ask first. [agy 776af6bf]
