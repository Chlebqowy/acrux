use super::*;

/// Mobile's `Vis | [View |] Diff | Hex | Term` pill switch; picking Hex opens the file in a hex tab.
fn mode_switch(ui: &mut Ui, t: &Tokens, active: EditorMode, can_preview: bool) -> Option<EditorMode> {
    let mut segments = vec![(EditorMode::Visual, "Vis")];
    if can_preview {
        segments.push((EditorMode::Preview, "View"));
    }
    segments.extend([(EditorMode::Diff, "Diff"), (EditorMode::Hex, "Hex"), (EditorMode::Terminal, "Term")]);
    let galleys = segments.iter().map(|(_, label)| CONTROL.galley(ui, label, Color32::WHITE));
    let galleys: Vec<_> = galleys.collect();
    let btn_w = galleys.iter().map(|g| g.size().x).fold(0.0, f32::max).ceil() + 14.0;
    let n = segments.len() as f32;
    let size = vec2(2.0 + 6.0 + n * btn_w + (n - 1.0) * 2.0, KEY_H);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter().clone();
    let track = Gradient::new(120.0, &[(0.0, t.raised), (1.0, mix(t.ramp[1], 0.10, t.bg))]);
    gradient_rect(&p, rect, RADIUS_PILL, &track);
    p.rect_stroke(rect, RADIUS_PILL, Stroke::new(1.0, t.border), StrokeKind::Inside);

    let mut picked = None;
    for (i, ((mode, label), g)) in segments.into_iter().zip(galleys).enumerate() {
        let b = Rect::from_min_size(pos2(rect.left() + 4.0 + i as f32 * (btn_w + 2.0), rect.top() + 4.0), vec2(btn_w, KEY_H - 8.0));
        let selected = active == mode;
        let resp = ui.interact(b, ui.scope_id().with(("ed-seg", label)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, selected, label));
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let fg = if selected {
            fx::box_shadows(&p, b, RADIUS_PILL, &[BoxShadow::new(0.0, 2.0, 10.0, 0.0, fade(t.ramp[1], 0.35))]);
            gradient_rect(&p, b, RADIUS_PILL, &t.fill_grad());
            t.on_fill
        } else {
            let h = fx::tween(ui.ctx(), resp.id.with("h"), if resp.hovered() { 1.0 } else { 0.0 }, 0.16, Ease::STANDARD);
            mix(t.text, h, t.muted)
        };
        p.galley(b.center() - g.size() / 2.0, g, fg);
        if resp.clicked() && !selected {
            picked = Some(mode);
        }
    }
    picked
}

/// Mobile's `.tui-toolbar`: horizontal scroll on the left with a pinned right-aligned Save button.
fn toolbar<R>(ui: &mut Ui, id: Id, width: f32, right_w: f32, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui) -> R) -> R {
    let vw = width.min(ui.available_width()).max(right_w.min(ui.available_width()));
    let (outer, _) = ui.allocate_exact_size(vec2(vw, KEY_H), Sense::hover());
    let right_rect = Rect::from_min_size(pos2((outer.right() - right_w).max(outer.left()), outer.top()), vec2(right_w.min(vw), KEY_H));
    let left_rect = Rect::from_min_max(outer.min, pos2((right_rect.left() - 6.0).max(outer.left()), outer.bottom()));

    let mut left_ui = ui.new_child(UiBuilder::new().max_rect(left_rect).layout(Layout::left_to_right(Align::Center)));
    left_ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
    left_ui.style_mut().always_scroll_the_only_direction = true;
    egui::ScrollArea::horizontal()
        .id_salt((id, "ed-toolbar"))
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(&mut left_ui, |ui| {
            ui.set_min_height(KEY_H);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                left(ui);
            });
        });

    let mut right_ui = ui.new_child(UiBuilder::new().max_rect(right_rect).layout(Layout::left_to_right(Align::Center)));
    right_ui.set_clip_rect(right_rect.intersect(ui.clip_rect()));
    right(&mut right_ui)
}

enum Action {
    Open,
    Close,
    SwitchKind,
    Command,
    Compare,
    Mode(EditorMode),
    Reload,
    Save,
}

pub(super) fn show(ui: &mut Ui, ed: &mut EditorState, t: &Tokens, base_id: Id, demo: bool, guide_cards: &[Rect]) -> Option<Message> {
    let area = ui.max_rect();
    let in_term = ed.active().mode == EditorMode::Terminal;
    let diff_mode = ed.active().mode == EditorMode::Diff;
    let dirty = ed.active().is_dirty();
    let locked = ed.active().unreadable;
    let hex = ed.active().mode == EditorMode::Hex;
    // No buffer to edit: rendered, diffed, or handed to the terminal editor.
    let preview = matches!(ed.active().mode, EditorMode::Preview | EditorMode::Diff | EditorMode::Terminal);
    let can_preview = !ed.hex_tab && ed.open_path().is_some_and(is_previewable);
    let can_undo = ed.active().can_undo();
    let can_redo = ed.active().can_redo();
    let find_open = ed.active().find_open;
    let wrap = ed.active().wrap;
    let font_size = ed.active().font_size;
    let has_path = ed.active().open_path.is_some();
    let file_name = ed.active().display_name(ed.settings.basename);
    let full_path = ed.active().open_path.clone().unwrap_or_else(|| "Untitled".to_owned());

    let save_label = if dirty { "Save" } else { "Saved" };
    let save_key = TuiKey::new(save_label, KeyLook::Agent).enabled(!locked && dirty);
    let save_w = save_key.width(ui);
    let bar_top = ui.cursor().top();
    let bar_w = fx::toolbar_width(area, bar_top, KEY_H, save_w + 76.0, guide_cards, GAP);

    let mut action = None;
    let save = toolbar(
        ui,
        base_id,
        bar_w,
        save_w,
        |ui| {
            if TuiKey::new("Open", KeyLook::Tone(t.info)).icon(Icon::Folder, 13.0).show(ui, t).tip("Open file (Ctrl+O)").clicked() {
                action = Some(Action::Open);
            }
            if TuiKey::new("Close", KeyLook::Tone(t.muted)).icon(Icon::Close, 12.0).show(ui, t).tip("Close pane / tab (Ctrl+Q)").clicked() {
                action = Some(Action::Close);
            }
            if !ed.hex_tab && has_path {
                match mode_switch(ui, t, ed.active().mode, can_preview) {
                    Some(EditorMode::Hex) => action = Some(Action::SwitchKind),
                    Some(mode) => action = Some(Action::Mode(mode)),
                    None => {}
                }
            }
            if ed.hex_tab
                && TuiKey::new("Text", KeyLook::Tone(t.info))
                    .enabled(has_path)
                    .show(ui, t)
                    .tip("Open this file in a text tab (> text)")
                    .clicked()
            {
                action = Some(Action::SwitchKind);
            }
            if !in_term && TuiKey::new("Cmd", KeyLook::Tone(t.info)).show(ui, t).tip("Micro command bar (Ctrl+E)").clicked() {
                action = Some(Action::Command);
            }
            let badge = if dirty { format!("{file_name} ●") } else { file_name.clone() };
            TuiKey::new(&badge, KeyLook::Tone(t.warning)).static_label().max_width(190.0).show(ui, t).tip(&full_path);

            let toggle = |on: bool| if on { KeyLook::Agent } else { KeyLook::Tone(t.info) };
            if diff_mode {
                let has_head = ed.active().git_baseline.is_some();
                if has_head
                    && TuiKey::new("HEAD", toggle(ed.active().diff.source == super::super::diff::DiffSource::Auto))
                        .show(ui, t)
                        .tip("Compare against git HEAD")
                        .clicked()
                {
                    ed.active_mut().diff.source = super::super::diff::DiffSource::Auto;
                }
                let saved_active = ed.active().diff.source == super::super::diff::DiffSource::Saved
                    || (!has_head && ed.active().diff.source == super::super::diff::DiffSource::Auto);
                if TuiKey::new("Disk", toggle(saved_active))
                    .show(ui, t)
                    .tip("Compare against last saved file on disk")
                    .clicked()
                {
                    ed.active_mut().diff.source = super::super::diff::DiffSource::Saved;
                }
                let cmp_active = matches!(ed.active().diff.source, super::super::diff::DiffSource::File(_));
                let cmp_label = match &ed.active().diff.source {
                    super::super::diff::DiffSource::File(p) => format!("vs {}", super::super::highlight::leaf_name(p)),
                    _ => "Compare…".into(),
                };
                if TuiKey::new(&cmp_label, toggle(cmp_active))
                    .max_width(150.0)
                    .show(ui, t)
                    .tip("Compare against another file (> diff <path>)")
                    .clicked()
                {
                    action = Some(Action::Compare);
                }
                let has_hunks = ed.active().diff.doc.as_ref().is_some_and(|d| !d.is_unchanged());
                if TuiKey::new("↑ Hunk", KeyLook::Tone(t.info))
                    .enabled(has_hunks)
                    .show(ui, t)
                    .tip("Previous change (Ctrl+P)")
                    .clicked()
                {
                    ed.active_mut().diff.step_hunk(false);
                }
                if TuiKey::new("↓ Hunk", KeyLook::Tone(t.info))
                    .enabled(has_hunks)
                    .show(ui, t)
                    .tip("Next change (Ctrl+N)")
                    .clicked()
                {
                    ed.active_mut().diff.step_hunk(true);
                }
                let has_folds = ed.active().diff.doc.as_ref().is_some_and(|d| !d.folds().is_empty());
                if has_folds {
                    let expanded = ed
                        .active()
                        .diff
                        .doc
                        .as_ref()
                        .is_some_and(super::super::diff::document::DiffDocument::all_expanded);
                    let label = if expanded { "Fold" } else { "Expand" };
                    if TuiKey::new(label, toggle(expanded))
                        .show(ui, t)
                        .tip(if expanded { "Collapse unchanged lines" } else { "Show all unchanged lines" })
                        .clicked()
                        && let Some(doc) = ed.active_mut().diff.doc.as_mut()
                    {
                        if expanded {
                            doc.collapse_all();
                        } else {
                            doc.expand_all();
                        }
                    }
                }
            }
            if !preview && TuiKey::new("Find", toggle(find_open)).show(ui, t).tip("Find or :line (Ctrl+F / Ctrl+L)").clicked() {
                if ed.hex_tab {
                    ed.open_bar("find ");
                    return;
                }
                let p = ed.active_mut();
                p.find_open = !p.find_open;
                if p.find_open {
                    p.focus_find = true;
                }
            }
            if !preview
                && TuiKey::new("Undo", KeyLook::Tone(t.ramp[2])).enabled(!locked && can_undo).show(ui, t).tip("Undo (Ctrl+Z)").clicked()
            {
                ed.active_mut().undo();
            }
            if !preview
                && TuiKey::new("Redo", KeyLook::Tone(t.ramp[2])).enabled(!locked && can_redo).show(ui, t).tip("Redo (Ctrl+Y)").clicked()
            {
                ed.active_mut().redo();
            }
            if !preview && TuiKey::new("Indent", KeyLook::Tone(t.muted)).enabled(!locked && !hex).show(ui, t).tip("Indent line").clicked() {
                let ts = ed.settings.tabsize_for(&ed.active().filetype());
                ed.active_mut().indent_lines(false, ts);
            }
            if !preview
                && TuiKey::new("Dedent", KeyLook::Tone(t.muted))
                    .enabled(!locked && !hex)
                    .show(ui, t)
                    .tip("Dedent line (Shift+Tab)")
                    .clicked()
            {
                let ts = ed.settings.tabsize_for(&ed.active().filetype());
                ed.active_mut().indent_lines(true, ts);
            }
            if !preview
                && TuiKey::new("Dup", KeyLook::Tone(t.muted)).enabled(!locked && !hex).show(ui, t).tip("Duplicate active line").clicked()
            {
                ed.active_mut().duplicate_lines();
            }
            if TuiKey::new("Split", toggle(ed.panes.len() > 1)).show(ui, t).tip("Vertical split (Ctrl+A / Ctrl+D switch splits)").clicked()
            {
                ed.split_pane(true, None);
            }
            if !preview && !hex && TuiKey::new("Wrap", toggle(wrap)).show(ui, t).tip("Toggle line wrap (Alt+Z)").clicked() {
                ed.active_mut().wrap = !wrap;
            }
            let can_zoom = !preview || diff_mode;
            if can_zoom && TuiKey::new("A−", KeyLook::Tone(t.info)).show(ui, t).tip("Zoom out (Alt+Shift+-)").clicked() {
                ed.active_mut().zoom_by(-1.0);
            }
            if can_zoom && (font_size - DEFAULT_FONT_SIZE).abs() > 0.25 {
                let pct = format!("{}%", ((font_size / DEFAULT_FONT_SIZE) * 100.0).round() as i32);
                if TuiKey::new(&pct, KeyLook::Agent).show(ui, t).tip("Reset zoom (Alt+Shift+0)").clicked() {
                    ed.active_mut().reset_zoom();
                }
            }
            if can_zoom && TuiKey::new("A+", KeyLook::Tone(t.info)).show(ui, t).tip("Zoom in (Alt+Shift+=)").clicked() {
                ed.active_mut().zoom_by(1.0);
            }
            if !in_term
                && TuiKey::new("Reload", KeyLook::Tone(t.warning)).enabled(has_path).show(ui, t).tip("Reload from disk (Ctrl+R)").clicked()
            {
                action = Some(Action::Reload);
            }
            if TuiKey::new("Keys", toggle(ed.help_open)).show(ui, t).tip("Micro keybindings (Ctrl+G)").clicked() {
                ed.help_open = !ed.help_open;
            }
        },
        |ui| save_key.show(ui, t).tip("Save (Ctrl+S)").clicked(),
    );

    let ctx = ui.ctx();
    match action.or(save.then_some(Action::Save))? {
        Action::Open => ed.pick_and_open_file(),
        Action::Close => ed.close_active_pane().map(Message::Error),
        Action::SwitchKind => {
            let line = if ed.hex_tab { "text" } else { "hex" };
            ed.run_bar_command(BarKind::Command, line, ctx, demo)
        }
        Action::Command => {
            ed.open_bar("");
            None
        }
        Action::Compare => ed.pick_and_compare_file(),
        Action::Mode(EditorMode::Terminal) => {
            let preferred = ed.term_editor.clone();
            ed.active_mut().open_term(&preferred, demo, ctx).err().map(Message::Error)
        }
        Action::Mode(mode) => {
            ed.active_mut().switch_text_mode(mode);
            None
        }
        Action::Reload => ed.apply_action(MicroAction::Reload, ctx, demo),
        Action::Save => ed.apply_action(MicroAction::Save, ctx, demo),
    }
}
