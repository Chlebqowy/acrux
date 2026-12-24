use super::*;
use crate::orbit::remote::link::Reply;

pub(super) fn show(ui: &mut Ui, pane: &mut EditorPane, t: &Tokens, id: Id) {
    let diff = &mut pane.diff;
    if let Some(result) = diff.pair_reply.as_ref().and_then(Reply::take) {
        diff.pair_reply = None;
        diff.compare_error = result.and_then(|v| diff.apply_pair(&v)).err();
    }
    if !diff.picker_open {
        return;
    }
    let mut go = false;
    let mut close = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
    egui::Frame::new()
        .fill(t.fx.glass_strong)
        .stroke(Stroke::new(1.0, t.border_strong))
        .corner_radius(CornerRadius::same(t.surface.ctrl_radius as u8))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(6., 4.);
            for (i, label) in ["Old", "New"].into_iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(label);
                    let width = (ui.available_width() - 54.).max(100.);
                    for (k, (input, hint, w)) in [
                        (&mut diff.paths[i], "File or draft", width * 0.62),
                        (
                            &mut diff.revisions[i],
                            "Git revision (HEAD~1, tag, branch…)",
                            width * 0.38,
                        ),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let resp = ui.add_sized(
                            vec2(w, 26.),
                            egui::TextEdit::singleline(input)
                                .id(id.with(("diff", i, k)))
                                .hint_text(hint)
                                .font(CODE_LINE.font_id())
                                .text_color(t.text),
                        );
                        go |= resp.lost_focus() && ui.input(|s| s.key_pressed(Key::Enter));
                    }
                    #[cfg(not(target_os = "android"))]
                    if pane.remote.is_none()
                        && TuiKey::new("", KeyLook::Tone(t.info))
                            .icon(Icon::Folder, 13.)
                            .show(ui, t)
                            .tip("Choose file")
                            .clicked()
                    {
                        let mut dialog = rfd::FileDialog::new();
                        if let Some(dir) = pane
                            .open_path
                            .as_deref()
                            .and_then(|p| std::path::Path::new(p).parent())
                            .filter(|p| p.is_dir())
                        {
                            dialog = dialog.set_directory(dir);
                        }
                        if let Some(file) = dialog.pick_file() {
                            diff.paths[i] = file.to_string_lossy().into_owned();
                        }
                    }
                });
            }
            ui.small("Blank path uses the draft, or the open file at the given Git revision.");
            ui.horizontal(|ui| {
                go |= TuiKey::new(
                    if diff.pair_reply.is_some() { "Loading…" } else { "Compare" },
                    KeyLook::Agent,
                )
                .enabled(diff.pair_reply.is_none())
                .show(ui, t)
                .clicked();
                close |= TuiKey::new("", KeyLook::Tone(t.muted))
                    .icon(Icon::Close, 12.)
                    .show(ui, t)
                    .clicked();
            });
            if let Some(err) = &diff.compare_error {
                ui.label(err);
            }
        });
    ui.add_space(GAP);
    if close {
        diff.picker_open = false;
        diff.pair_reply = None;
    } else if go && diff.pair_reply.is_none() {
        let cwd = pane.remote.as_ref().map(|r| r.base.as_str()).unwrap_or_default();
        let msg =
            diff.pair_request(pane.open_path.as_deref().unwrap_or_default(), cwd, &pane.draft);
        diff.pair_reply = Some(if let Some(remote) = &pane.remote {
            remote.link.request(msg)
        } else {
            let (tx, rx) = std::sync::mpsc::channel();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let result = std::env::current_dir()
                    .map_err(|e| e.to_string())
                    .and_then(|cwd| crate::orbit::git::compare_files(&msg, &cwd));
                let _ = tx.send(result);
                ctx.request_repaint();
            });
            Reply::from_receiver(rx)
        });
    }
}
