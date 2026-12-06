//! Markdown opens rendered from the chat and the file manager; "Edit" shows its source.

use acrux::ui::Shell;
use acrux::ui::editor::EditorMode;

#[test]
fn markdown_opens_rendered_and_edit_switches_the_same_tab_to_its_source() {
    let dir = std::env::temp_dir().join(format!("acrux-preview-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (doc, code) = (dir.join("notes.md"), dir.join("main.rs"));
    std::fs::write(&doc, "# Notes\n").unwrap();
    std::fs::write(&code, "fn main() {}\n").unwrap();

    let shell = Shell::with_demo(Some("populated".to_owned()));
    shell.with(&egui::Context::default(), |acrux| {
        let mode = |acrux: &mut acrux::ui::Acrux| acrux.focused_mut().and_then(|t| t.editor_mut()).map(|ed| ed.active().mode);
        acrux.open_preview(doc.clone());
        assert_eq!(mode(acrux), Some(EditorMode::Preview));
        let tabs = acrux.tabs.len();

        // "Edit" on the same file: its source, in the same tab, with the unsaved draft kept.
        acrux.focused_mut().unwrap().editor_mut().unwrap().active_mut().draft = "# Draft\n".into();
        acrux.open_editor(Some(doc.clone()), None);
        assert_eq!(mode(acrux), Some(EditorMode::Visual));
        acrux.open_preview(doc.clone());
        assert_eq!(mode(acrux), Some(EditorMode::Preview));
        assert_eq!(acrux.focused().unwrap().editor().unwrap().active().draft, "# Draft\n");
        assert_eq!(acrux.tabs.len(), tabs);

        // Nothing to render in code.
        acrux.open_preview(code.clone());
        assert_eq!(mode(acrux), Some(EditorMode::Visual));
    });
    std::fs::remove_dir_all(&dir).unwrap();
}
