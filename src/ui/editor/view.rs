//! Editor tab UI, stolen and adapted from Orbit mobile (`agy-pocket/android-egui/src/editor.rs`
//! and `terminal.rs`) to Acrux's [`Tokens`], [`fx`], and desktop input.


use egui::text::{CCursor, CCursorRange, CharIndex};
use egui::{
    Align, Color32, CornerRadius, Id, Key, Layout, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, TextFormat, Ui, UiBuilder, pos2, vec2,
};

use super::super::tip::Tip;
use super::config::MicroAction;
use super::highlight::{
    DiffMark, HighlightOpts, build_editor_layout_job, find_matches, matching_bracket_line,
    parse_goto_line,
};
use super::{BarKind, DEFAULT_FONT_SIZE, EditorMode, EditorPane, EditorState, is_previewable};
use crate::ui::fonts::{self, TextStyle, Weight};
use crate::ui::fx::selected_line::{paint_inactive_line, paint_selected_line};
use crate::ui::fx::{self, BoxShadow, Ease, Fx};
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::markdown;
use crate::ui::paint::{Gradient, fade, gradient_rect, mix};
use crate::ui::style::Tokens;
use crate::ui::typography::{CODE, CODE_LINE, COMMAND, CONTROL, META, PATH_VALUE, TEXT, TEXT_BOLD};

const GAP: f32 = 8.0;
const SEG_H: f32 = 30.0;
const FOOTER_H: f32 = 38.0;
/// Room around the status bar for its ring and glow, which the tab would otherwise clip.
const FOOTER_PAD: egui::Vec2 = vec2(2.0, 4.0);
const RADIUS_PILL: f32 = 999.0;

#[derive(Debug, Clone, Copy)]
enum KeyLook {
    Agent,
    Tone(Color32),
}

struct TuiKey<'a> {
    label: &'a str,
    look: KeyLook,
    icon: Option<(Icon, f32)>,
    enabled: bool,
    static_label: bool,
    max_width: Option<f32>,
}

impl<'a> TuiKey<'a> {
    fn new(label: &'a str, look: KeyLook) -> Self {
        Self { label, look, icon: None, enabled: true, static_label: false, max_width: None }
    }

    fn icon(mut self, icon: Icon, size: f32) -> Self {
        self.icon = Some((icon, size));
        self
    }

    fn enabled(mut self, yes: bool) -> Self {
        self.enabled = yes;
        self
    }

    fn static_label(mut self) -> Self {
        self.static_label = true;
        self
    }

    fn max_width(mut self, w: f32) -> Self {
        self.max_width = Some(w);
        self
    }

    fn lead(&self) -> f32 {
        match self.icon {
            Some((_, s)) if !self.label.is_empty() => s + 4.0,
            Some((_, s)) => s,
            None => 0.0,
        }
    }

    fn width(&self, ui: &Ui) -> f32 {
        let g = CONTROL.galley(ui, self.label, Color32::WHITE);
        let natural = (22.0 + self.lead() + g.size().x).max(SEG_H);
        self.max_width.map_or(natural, |m| natural.min(m))
    }

    fn show(self, ui: &mut Ui, t: &Tokens) -> Response {
        let w = self.width(ui);
        let sense = if self.static_label || !self.enabled { Sense::hover() } else { Sense::click() };
        let (rect, resp) = ui.allocate_exact_size(vec2(w, SEG_H), sense);
        if resp.hovered() && self.enabled && !self.static_label {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let o = if self.enabled { 1.0 } else { 0.42 };
        let hover = if self.enabled && !self.static_label && resp.hovered() { 1.0 } else { 0.0 };
        let p = ui.painter();
        let radius = fx::RADIUS_SM;
        let fg = match self.look {
            KeyLook::Agent => {
                let g = Gradient::even(120.0, &[t.fill[0], t.fill[1]]).gamma_multiply(o);
                gradient_rect(p, rect, radius, &g);
                p.rect_stroke(rect, radius, Stroke::new(1.0, fade(t.ramp[0], 0.45 * o)), StrokeKind::Inside);
                t.on_fill
            }
            KeyLook::Tone(tone) => {
                p.rect_filled(rect, radius, t.raised.gamma_multiply(o));
                let tint = Gradient::new(
                    135.0,
                    &[
                        (0.0, fade(tone, (0.14 + 0.10 * hover) * o)),
                        (1.0, fade(tone, (0.06 + 0.08 * hover) * o)),
                    ],
                );
                gradient_rect(p, rect, radius, &tint);
                p.rect_stroke(
                    rect,
                    radius,
                    Stroke::new(1.0, mix(tone, 0.34, t.border).gamma_multiply(o)),
                    StrokeKind::Inside,
                );
                mix(tone, 0.65, t.text)
            }
        };
        let fg = fg.gamma_multiply(o);
        let max_text = (w - 20.0 - self.lead()).max(8.0);
        let g = CONTROL.galley_ellipsized(ui, self.label, fg, max_text);
        let content = self.lead() + g.size().x;
        let mut x = rect.center().x - content / 2.0;
        if let Some((icon, size)) = self.icon {
            paint_icon(p, icon, pos2(x + size / 2.0, rect.center().y), size, fg);
            x += size + 4.0;
        }
        if !self.label.is_empty() {
            p.galley(pos2(x, rect.center().y - g.size().y / 2.0), g, fg);
        }
        resp
    }
}

/// Mobile's `.segmented` pill switch (`Visual | View`); hex has its own tab.
fn mode_switch(ui: &mut Ui, t: &Tokens, active: EditorMode) -> Option<EditorMode> {
    let segments: &[(EditorMode, &str)] = &[(EditorMode::Visual, "Visual"), (EditorMode::Preview, "View")];
    let galleys = segments.iter().map(|(_, label)| CONTROL.galley(ui, label, Color32::WHITE));
    let galleys: Vec<_> = galleys.collect();
    let btn_w = galleys.iter().map(|g| g.size().x).fold(0.0, f32::max).ceil() + 14.0;
    let n = segments.len() as f32;
    let size = vec2(2.0 + 6.0 + n * btn_w + (n - 1.0) * 2.0, SEG_H);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter().clone();
    let track = Gradient::new(120.0, &[(0.0, t.raised), (1.0, mix(t.ramp[1], 0.10, t.bg))]);
    gradient_rect(&p, rect, RADIUS_PILL, &track);
    p.rect_stroke(rect, RADIUS_PILL, Stroke::new(1.0, t.border), StrokeKind::Inside);

    let mut picked = None;
    for (i, ((mode, label), g)) in segments.iter().copied().zip(galleys).enumerate() {
        let b = Rect::from_min_size(
            pos2(rect.left() + 4.0 + i as f32 * (btn_w + 2.0), rect.top() + 4.0),
            vec2(btn_w, SEG_H - 8.0),
        );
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
fn toolbar<R>(
    ui: &mut Ui,
    id: Id,
    width: f32,
    right_w: f32,
    left: impl FnOnce(&mut Ui),
    right: impl FnOnce(&mut Ui) -> R,
) -> R {
    let vw = width.min(ui.available_width()).max(right_w.min(ui.available_width()));
    let (outer, _) = ui.allocate_exact_size(vec2(vw, SEG_H), Sense::hover());
    let right_rect = Rect::from_min_size(pos2((outer.right() - right_w).max(outer.left()), outer.top()), vec2(right_w.min(vw), SEG_H));
    let left_rect = Rect::from_min_max(outer.min, pos2((right_rect.left() - 6.0).max(outer.left()), outer.bottom()));

    let mut left_ui = ui.new_child(UiBuilder::new().max_rect(left_rect).layout(Layout::left_to_right(Align::Center)));
    left_ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
    left_ui.style_mut().always_scroll_the_only_direction = true;
    egui::ScrollArea::horizontal()
        .id_salt((id, "ed-toolbar"))
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(&mut left_ui, |ui| {
            ui.set_min_height(SEG_H);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                left(ui);
            });
        });

    let mut right_ui = ui.new_child(UiBuilder::new().max_rect(right_rect).layout(Layout::left_to_right(Align::Center)));
    right_ui.set_clip_rect(right_rect.intersect(ui.clip_rect()));
    right(&mut right_ui)
}

/// Draws the Editor tab inside the body area. Returns an optional toast message.
pub fn show(
    ui: &mut Ui,
    ed: &mut EditorState,
    t: &Tokens,
    frost: Option<fx::Frost>,
    tab_id: u64,
    demo: bool,
) -> Option<String> {
    let mut toast: Option<String> = None;
    let base_id = Id::unique(("acrux-editor", tab_id));
    // Every gap is an explicit `GAP`; egui's own spacing would push the footer out of the tab.
    ui.spacing_mut().item_spacing.y = 0.0;
    // The tab's own area, read before any content can grow it: the status bar is pinned to it.
    let area = ui.max_rect();
    let foot_end = area.max - FOOTER_PAD;
    let footer = Rect::from_min_max(pos2(area.left() + FOOTER_PAD.x, foot_end.y - FOOTER_H), foot_end);

    // Like micro, the next key press clears the info bar.
    if ed.keyboard && ed.info.is_some() && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))) {
        ed.info = None;
    }

    // Handle micro keyboard shortcuts before widgets consume them.
    let mut triggered: Vec<MicroAction> = Vec::new();
    let zoom_delta = ui.input(|i| i.zoom_delta());
    if ed.active().mode != EditorMode::Preview && (zoom_delta - 1.0).abs() > 0.01 {
        ed.active_mut().zoom_scale(zoom_delta);
    }

    // Collect matching micro actions from key presses (unless typing in find/command bar,
    // where only Escape is intercepted).
    let in_aux_bar = ed.cmd_bar.is_some() || ed.active().mode != EditorMode::Preview && ed.active().find_open && ui.ctx().memory(|m| {
        m.focused().is_some_and(|fid| fid == base_id.with("find-input"))
    });
    if ed.keyboard {
        ui.input_mut(|input| {
            let mut i = 0;
            while i < input.events.len() {
                let act = match &input.events[i] {
                    egui::Event::Key { key, pressed: true, modifiers, .. } => {
                        if in_aux_bar {
                            if *key == Key::Escape {
                                Some(MicroAction::Escape)
                            } else {
                                None
                            }
                        } else {
                            ed.bindings.lookup(*key, *modifiers)
                        }
                    }
                    _ => None,
                };
                if let Some(action) = act {
                    // Let egui's TextEdit handle SelectAll and other plain text keys natively.
                    if !ed.is_text_key(action) {
                        input.events.remove(i);
                        // Drop any synthetic text event paired with Alt shortcuts.
                        if i < input.events.len() && matches!(input.events[i], egui::Event::Text(_)) {
                            input.events.remove(i);
                        }
                        triggered.push(action);
                        continue;
                    }
                }
                i += 1;
            }
        });

        // Keep keyboard focus on the editor whenever Editor mode is active and no aux bar holds it.
        if !in_aux_bar
            && !ed.active().focus_find
            && ed.active().mode != EditorMode::Preview
            && ui.ctx().memory(|m| m.focused().is_none())
        {
            ed.active_mut().focus_editor = true;
        }
    }

    let ctx = ui.ctx().clone();
    for action in triggered {
        if let Some(msg) = ed.apply_action(action, &ctx, demo) {
            toast = Some(msg);
        }
    }

    // 1. Toolbar
    let dirty = ed.active().is_dirty();
    let locked = ed.active().unreadable;
    let hex = ed.active().mode == EditorMode::Hex;
    let preview = ed.active().mode == EditorMode::Preview;
    let can_preview = !ed.hex_tab && ed.open_path().is_some_and(is_previewable);
    let can_undo = ed.active().can_undo();
    let can_redo = ed.active().can_redo();
    let find_open = ed.active().find_open;
    let wrap = ed.active().wrap;
    let highlight = ed.active().highlight;
    let font_size = ed.active().font_size;
    let has_path = ed.active().open_path.is_some();
    let file_name = ed.active().display_name(ed.settings.basename);
    let full_path = ed.active().open_path.clone().unwrap_or_else(|| "Untitled".to_owned());

    let guide_cards = crate::ui::mode::guide_cards(ui.ctx());
    let save_label = if dirty { "Save" } else { "Saved" };
    let save_key = TuiKey::new(save_label, KeyLook::Agent).enabled(!locked && dirty);
    let save_w = save_key.width(ui);
    let bar_top = ui.cursor().top();
    let bar_w = fx::toolbar_width(area, bar_top, SEG_H, save_w + 76.0, &guide_cards, GAP);

    let mut want_open = false;
    let mut want_close = false;
    let mut want_mode: Option<EditorMode> = None;
    let mut want_switch_kind = false;
    let mut want_cmd = false;
    let mut want_reload = false;
    let mut want_save = false;

    want_save |= toolbar(
        ui,
        base_id,
        bar_w,
        save_w,
        |ui| {
            if TuiKey::new("Open", KeyLook::Tone(t.info)).icon(Icon::Folder, 13.0).show(ui, t).tip("Open file (Ctrl+O)").clicked() {
                want_open = true;
            }
            if TuiKey::new("Close", KeyLook::Tone(t.muted)).icon(Icon::Close, 12.0).show(ui, t).tip("Close pane / tab (Ctrl+Q)").clicked() {
                want_close = true;
            }
            if !ed.hex_tab && can_preview {
                want_mode = mode_switch(ui, t, ed.active().mode);
            }
            if TuiKey::new(if ed.hex_tab { "Text" } else { "Hex" }, KeyLook::Tone(t.info))
                .enabled(has_path)
                .show(ui, t)
                .tip(if ed.hex_tab { "Open this file in a text tab (> text)" } else { "Open this file in a hex tab (> hex)" })
                .clicked()
            {
                want_switch_kind = true;
            }
            if TuiKey::new("Cmd", KeyLook::Tone(t.info)).show(ui, t).tip("Micro command bar (Ctrl+E)").clicked() {
                want_cmd = true;
            }
            let badge = if dirty { format!("{file_name} ●") } else { file_name.clone() };
            TuiKey::new(&badge, KeyLook::Tone(t.warning))
                .static_label()
                .max_width(190.0)
                .show(ui, t)
                .tip(&full_path);

            let toggle = |on: bool| if on { KeyLook::Agent } else { KeyLook::Tone(t.info) };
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
            if !preview && TuiKey::new("Undo", KeyLook::Tone(t.ramp[2])).enabled(!locked && can_undo).show(ui, t).tip("Undo (Ctrl+Z)").clicked() {
                ed.active_mut().undo();
            }
            if !preview && TuiKey::new("Redo", KeyLook::Tone(t.ramp[2])).enabled(!locked && can_redo).show(ui, t).tip("Redo (Ctrl+Y)").clicked() {
                ed.active_mut().redo();
            }
            if !preview && TuiKey::new("Indent", KeyLook::Tone(t.muted)).enabled(!locked && !hex).show(ui, t).tip("Indent line").clicked() {
                let ts = ed.settings.tabsize_for(&ed.active().filetype());
                ed.active_mut().indent_lines(false, ts);
            }
            if !preview && TuiKey::new("Dedent", KeyLook::Tone(t.muted)).enabled(!locked && !hex).show(ui, t).tip("Dedent line (Shift+Tab)").clicked() {
                let ts = ed.settings.tabsize_for(&ed.active().filetype());
                ed.active_mut().indent_lines(true, ts);
            }
            if !preview && TuiKey::new("Dup", KeyLook::Tone(t.muted)).enabled(!locked && !hex).show(ui, t).tip("Duplicate active line").clicked() {
                ed.active_mut().duplicate_lines();
            }
            if TuiKey::new("Split", toggle(ed.panes.len() > 1)).show(ui, t).tip("Vertical split (Ctrl+A / Ctrl+D switch splits)").clicked() {
                ed.split_pane(true, None);
            }
            if !preview && !hex && TuiKey::new("Wrap", toggle(wrap)).show(ui, t).tip("Toggle line wrap (Alt+Z)").clicked() {
                ed.active_mut().wrap = !wrap;
            }
            if !preview && !hex
                && TuiKey::new("Highlight", toggle(highlight)).show(ui, t).tip("Toggle syntax highlighting").clicked()
            {
                ed.active_mut().highlight = !highlight;
            }
            if !preview && TuiKey::new("A−", KeyLook::Tone(t.info)).show(ui, t).tip("Zoom out (Alt+Shift+-)").clicked() {
                ed.active_mut().zoom_by(-1.0);
            }
            if !preview && (font_size - DEFAULT_FONT_SIZE).abs() > 0.25 {
                let pct = format!("{}%", ((font_size / DEFAULT_FONT_SIZE) * 100.0).round() as i32);
                if TuiKey::new(&pct, KeyLook::Agent).show(ui, t).tip("Reset zoom (Alt+Shift+0)").clicked() {
                    ed.active_mut().reset_zoom();
                }
            }
            if !preview && TuiKey::new("A+", KeyLook::Tone(t.info)).show(ui, t).tip("Zoom in (Alt+Shift+=)").clicked() {
                ed.active_mut().zoom_by(1.0);
            }
            if TuiKey::new("Reload", KeyLook::Tone(t.warning)).enabled(has_path).show(ui, t).tip("Reload from disk (Ctrl+R)").clicked() {
                want_reload = true;
            }
            if TuiKey::new("Keys", toggle(ed.help_open)).show(ui, t).tip("Micro keybindings (Ctrl+G)").clicked() {
                ed.help_open = !ed.help_open;
            }
        },
        |ui| save_key.show(ui, t).tip("Save (Ctrl+S)").clicked(),
    );

    if want_open {
        if let Some(msg) = ed.pick_and_open_file() {
            toast = Some(msg);
        }
    } else if want_close {
        ed.close_active_pane();
    } else if want_switch_kind {
        let line = if ed.hex_tab { "text" } else { "hex" };
        toast = ed.run_bar_command(BarKind::Command, line, &ctx, demo);
    } else if want_cmd {
        ed.open_bar("");
    } else if let Some(mode) = want_mode {
        ed.active_mut().switch_text_mode(mode);
    } else if want_reload {
        if let Some(msg) = ed.apply_action(MicroAction::Reload, &ctx, demo) {
            toast = Some(msg);
        }
    } else if want_save
        && let Some(msg) = ed.apply_action(MicroAction::Save, &ctx, demo)
    {
        toast = Some(msg);
    }

    ui.add_space(GAP);

    // 2. Find & Go-to-line bar (.ve-findbar)
    if ed.active().mode == EditorMode::Visual && ed.active().find_open {
        show_find_bar(ui, ed.active_mut(), t, base_id.with("find-input"));
        ui.add_space(GAP);
    }

    // 3. Error banner
    if let Some(err) = ed.active().file_error.clone() {
        let mut switch_hex = false;
        let mut retry = false;
        egui::Frame::new()
            .fill(fade(t.danger, 0.14))
            .stroke(Stroke::new(1.0, fade(t.danger, 0.55)))
            .corner_radius(CornerRadius::same(fx::RADIUS_SM as u8))
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(TEXT.rich(&err).color(t.danger));
                    if TuiKey::new("Retry", KeyLook::Tone(t.warning)).show(ui, t).clicked() {
                        retry = true;
                    }
                    if err.contains("UTF-8") && TuiKey::new("Open in Hex", KeyLook::Agent).show(ui, t).clicked() {
                        switch_hex = true;
                    }
                });
            });
        if retry {
            let _ = ed.apply_action(MicroAction::Reload, &ctx, demo);
        } else if switch_hex && let Some(p) = ed.active().open_path.clone() {
            ed.pending_open = Some((p.into(), true));
        }
        ui.add_space(GAP);
    }

    // Reserve height for bottom panels (optional help, shell output, command bar, and glass footer).
    let cmd_h = if ed.cmd_bar.is_some() { 36.0 + GAP } else if ed.info.is_some() { FOOTER_H + GAP } else { 0.0 };
    let out_h = if ed.shell_output.is_some() { 98.0 + GAP } else { 0.0 };
    let help_h = if ed.help_open { 152.0 + GAP } else { 0.0 };
    let surface_h = (footer.top() - GAP - ui.cursor().top() - cmd_h - out_h - help_h).max(40.0);

    // 4. Main editor surface(s)
    let surface = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), surface_h));
    let _ = ui.allocate_exact_size(surface.size(), Sense::hover());

    let pane_count = ed.panes.len();
    let split_vertical = ed.split_vertical;
    let settings = ed.settings.clone();
    let active_pane = ed.active_pane;
    let keyboard = ed.keyboard;
    let mut clicked_pane: Option<usize> = None;

    for (idx, pane) in ed.panes.iter_mut().enumerate() {
        let pane_rect = split_rect(surface, idx, pane_count, split_vertical, GAP);
        let is_active = idx == active_pane;
        let mut child = ui.new_child(UiBuilder::new().max_rect(pane_rect).id_salt((base_id, "pane", pane.id)));
        child.set_clip_rect(pane_rect.intersect(ui.clip_rect()));
        if show_pane(
            &mut child,
            pane,
            pane_rect,
            t,
            frost,
            &settings,
            is_active,
            keyboard,
            pane_count > 1,
            &guide_cards,
        ) {
            clicked_pane = Some(idx);
        }
    }
    if let Some(idx) = clicked_pane {
        ed.active_pane = idx;
    }

    // 5. Optional Help panel (Ctrl+G)
    if ed.help_open {
        ui.add_space(GAP);
        show_help_panel(ui, ed, t, 150.0);
    }

    // 6. Optional Shell output card (Alt+E)
    if ed.shell_output.is_some() {
        ui.add_space(GAP);
        let mut close_out = false;
        let out_text = ed.shell_output.clone().unwrap_or_default();
        egui::Frame::new()
            .fill(t.fx.glass_strong)
            .stroke(Stroke::new(1.0, t.border_strong))
            .corner_radius(CornerRadius::same(fx::RADIUS_SM as u8))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.set_height(84.0);
                ui.horizontal(|ui| {
                    ui.label(TEXT_BOLD.rich("Shell output").color(t.accent));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if TuiKey::new("", KeyLook::Tone(t.muted)).icon(Icon::Close, 11.0).show(ui, t).clicked() {
                            close_out = true;
                        }
                    });
                });
                egui::ScrollArea::vertical().id_salt((base_id, "shell-out")).max_height(52.0).show(ui, |ui| {
                    ui.add(egui::Label::new(CODE.rich(out_text).color(t.text2)).selectable(true));
                });
            });
        if close_out {
            ed.shell_output = None;
        }
    }

    // 7. Optional Command / Shell bar (Ctrl+E / Alt+E)
    if ed.cmd_bar.is_some() {
        ui.add_space(GAP);
        if let Some(msg) = show_command_bar(ui, ed, t, base_id, demo) {
            toast = Some(msg);
        }
    }

    // 7b. Micro's info bar: the last message (saved, errors) where the command bar goes.
    if ed.cmd_bar.is_none()
        && let Some((msg, error, _)) = ed.info.clone()
    {
        ui.add_space(GAP);
        let mut dismiss = false;
        let tone = if error { t.danger } else { t.success };
        // The same floating glass as the status bar below it, as micro's info line.
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), FOOTER_H), Sense::hover());
        let env = fx::Env { t: &t.fx, frost, busy: false, launching: false, fx: Fx::of(ui.ctx()) };
        fx::composer(ui.painter(), row, &env, Some(tone));
        let mut row_ui = ui.new_child(
            UiBuilder::new().max_rect(row.shrink2(vec2(12.0, 4.0))).layout(Layout::left_to_right(Align::Center)),
        );
        row_ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
        status_pill(&mut row_ui, if error { "Error" } else { "OK" }, fade(tone, 0.14), tone, Some(fade(tone, 0.36)), true);
        row_ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            dismiss = TuiKey::new("", KeyLook::Tone(t.muted)).icon(Icon::Close, 11.0).show(ui, t).clicked();
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(egui::Label::new(CODE_LINE.rich(&msg).color(t.text)).truncate());
            });
        });
        if dismiss {
            ed.info = None;
        }
    }

    // 8. Floating glass status bar footer (mobile's `fx::composer` bottom bar), drawn last so
    // panels that don't fit a short window go under it instead of pushing it out.
    show_status_bar(ui, footer, ed, t, frost, base_id);

    // Messages go to the info bar, not a toast.
    if let Some(msg) = toast.take() {
        let now = ui.input(|i| i.time);
        ed.info = Some((msg.clone(), super::commands::is_error(&msg), now));
    }
    None
}

fn split_rect(area: Rect, idx: usize, count: usize, vertical: bool, gap: f32) -> Rect {
    if count <= 1 {
        return area;
    }
    let n = count as f32;
    if vertical {
        let w = ((area.width() - gap * (n - 1.0)) / n).max(80.0);
        let x = area.left() + idx as f32 * (w + gap);
        Rect::from_min_size(pos2(x, area.top()), vec2(w, area.height()))
    } else {
        let h = ((area.height() - gap * (n - 1.0)) / n).max(60.0);
        let y = area.top() + idx as f32 * (h + gap);
        Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), h))
    }
}

fn show_find_bar(ui: &mut Ui, pane: &mut EditorPane, t: &Tokens, input_id: Id) {
    let total_lines = pane.total_lines();
    let goto_line = parse_goto_line(&pane.find_query, total_lines);
    let matches = if goto_line.is_none() && !pane.find_query.trim().is_empty() {
        find_matches(&pane.draft, &pane.find_query)
    } else {
        Vec::new()
    };
    if !matches.is_empty() && pane.match_idx >= matches.len() {
        pane.match_idx = 0;
    }

    egui::Frame::new()
        .fill(t.fx.glass_strong)
        .stroke(Stroke::new(1.0, t.border_strong))
        .corner_radius(CornerRadius::same(fx::RADIUS_SM as u8))
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            let count = if let Some(ln) = goto_line {
                format!("Ln {ln}")
            } else if pane.find_query.trim().is_empty() {
                String::new()
            } else if matches.is_empty() {
                "0/0".into()
            } else {
                format!("{}/{}", pane.match_idx + 1, matches.len())
            };
            let has_matches = !matches.is_empty();
            let prev = TuiKey::new("↑", KeyLook::Tone(t.info)).enabled(has_matches);
            let next = TuiKey::new("↓", KeyLook::Tone(t.info)).enabled(has_matches);
            let close = TuiKey::new("", KeyLook::Tone(t.muted)).icon(Icon::Close, 12.0);
            let count_w = if count.is_empty() { 0.0 } else { META.galley(ui, &count, t.text2).size().x + 8.0 };
            let controls_w = prev.width(ui) + next.width(ui) + close.width(ui) + 18.0 + count_w;

            ui.horizontal(|ui| {
                let (sr, _) = ui.allocate_exact_size(vec2(16.0, SEG_H), Sense::hover());
                paint_icon(ui.painter(), Icon::Search, sr.center(), 13.0, t.muted);
                let avail = (ui.available_width() - controls_w - 6.0).max(80.0);
                let resp = ui.add_sized(
                    vec2(avail, 26.0),
                    egui::TextEdit::singleline(&mut pane.find_query)
                        .id(input_id)
                        .hint_text("Find or :line")
                        .font(CODE_LINE.font_id())
                        .text_color(t.text),
                );
                if std::mem::take(&mut pane.focus_find) {
                    resp.request_focus();
                }
                if resp.changed() {
                    if let Some(ln) = parse_goto_line(&pane.find_query, total_lines) {
                        pane.goto_line(ln);
                    } else if let Some(&(ln, _, _)) = matches.first() {
                        pane.match_idx = 0;
                        pane.goto_line(ln);
                    }
                }
                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    if let Some(ln) = goto_line {
                        pane.goto_line(ln);
                        pane.find_open = false;
                        pane.focus_editor = true;
                    } else if has_matches {
                        pane.match_idx = (pane.match_idx + 1) % matches.len();
                        pane.goto_line(matches[pane.match_idx].0);
                        resp.request_focus();
                    }
                }
                if !count.is_empty() {
                    ui.label(META.rich(count).color(t.text2));
                }
                if prev.show(ui, t).tip("Previous match (Ctrl+P)").clicked() {
                    pane.match_idx = if pane.match_idx == 0 { matches.len() - 1 } else { pane.match_idx - 1 };
                    pane.goto_line(matches[pane.match_idx].0);
                }
                if next.show(ui, t).tip("Next match (Ctrl+N)").clicked() {
                    pane.match_idx = (pane.match_idx + 1) % matches.len();
                    pane.goto_line(matches[pane.match_idx].0);
                }
                if close.show(ui, t).tip("Close find (Esc)").clicked() {
                    pane.find_open = false;
                    pane.focus_editor = true;
                }
            });
            if let Some((ln, col, snippet)) = matches.get(pane.match_idx) {
                ui.add(
                    egui::Label::new(
                        PATH_VALUE.rich(format!("Ln {ln}, Col {col}: {snippet}"))
                            .color(t.accent),
                    )
                    .truncate(),
                );
            }
        });
}

#[allow(clippy::too_many_arguments)]
fn show_pane(
    ui: &mut Ui,
    pane: &mut EditorPane,
    surface: Rect,
    t: &Tokens,
    frost: Option<fx::Frost>,
    settings: &super::config::MicroSettings,
    is_active: bool,
    keyboard: bool,
    multi_pane: bool,
    guide_cards: &[Rect],
) -> bool {
    let border = if multi_pane && is_active { t.line } else { t.fx.border };
    let fx_now = Fx::of(ui.ctx());
    let fit = crate::ui::mode::guide_fit(ui.ctx());
    let notched = fx::work_surface_fit(
        ui.painter(),
        surface,
        t.work.background,
        border,
        frost,
        fx_now,
        guide_cards,
        GAP,
        fit,
    );

    let mut became_active = false;
    let total_lines = pane.total_lines();
    pane.active_line = pane.active_line.clamp(1, total_lines);

    let layer_id = ui.painter().layer_id();
    let start_idx = ui.ctx().graphics(|g| g.get(layer_id).map_or(0, |l| l.next_idx().0));
    let inner = notched.inner;
    let mut inner_ui = ui.new_child(UiBuilder::new().max_rect(inner));
    inner_ui.set_clip_rect(inner.intersect(ui.clip_rect()));

    if pane.unreadable {
        inner_ui.centered_and_justified(|ui| {
            ui.label(egui::RichText::new("File cannot be displayed as text").color(t.muted));
        });
    } else if pane.mode == EditorMode::Hex {
        let font_size = pane.font_size;
        let keys = (keyboard && is_active).then(|| std::mem::take(&mut pane.focus_editor));
        became_active = pane.hex.show(&mut inner_ui, t, inner.height(), font_size, pane.id, keys);
    } else if pane.mode == EditorMode::Preview {
        let viewport = preview_viewport(inner, guide_cards);
        became_active = inner_ui.rect_contains_pointer(viewport)
            && inner_ui.input(|input| input.pointer.primary_pressed());
        if viewport.is_positive() {
            let mut preview_ui = inner_ui.new_child(UiBuilder::new().max_rect(viewport));
            preview_ui.set_clip_rect(viewport.intersect(inner_ui.clip_rect()));
            show_preview(&mut preview_ui, pane, t, viewport.height());
        }
    } else {
        if pane.poll_git_baseline() {
            inner_ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
        }
        let font_size = pane.font_size;
        let diff_marks = if settings.diffgutter { pane.diff_marks() } else { Vec::new() };
        let ft = pane.filetype();
        let show_tabs = settings.show_tabs_for(&ft);
        let match_brace_line = if settings.highlight_matching_brace() {
            matching_bracket_line(&pane.draft, pane.active_line).map(|(_, ln)| ln)
        } else {
            None
        };
        let query = if pane.find_open && parse_goto_line(&pane.find_query, total_lines).is_none() {
            pane.find_query.clone()
        } else {
            String::new()
        };
        let path_str = pane.open_path.clone().unwrap_or_else(|| "untitled.txt".to_owned());
        let highlight = pane.highlight && pane.mode == EditorMode::Visual;
        let wrap = pane.wrap;
        let active_line = pane.active_line;
        let extra_lines = pane.extra_lines.clone();

        let scroll = if wrap {
            egui::ScrollArea::vertical()
        } else {
            egui::ScrollArea::both()
        };

        scroll
            // Per file, so one file's scroll position never carries over to the next.
            .id_salt(("acrux-ed-scroll", pane.id, &path_str))
            .max_height(inner.height())
            .auto_shrink([false, false])
            .show(&mut inner_ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;

                    // Line number + diff gutter
                    if settings.ruler
                        && let Some(ln) = paint_gutter(
                            ui,
                            t,
                            total_lines,
                            active_line,
                            &extra_lines,
                            &diff_marks,
                            font_size,
                            pane.id,
                        )
                    {
                        pane.goto_line(ln);
                        became_active = true;
                    }

                    // Editable code body with orbital active-line effect
                    let body_margin = egui::Margin::symmetric(8, 8);
                    egui::Frame::new().inner_margin(body_margin).show(ui, |ui| {
                        let avail_w = ui.available_width().max(240.0);
                        let font = fonts::mono(Weight::W400, font_size);
                        let row_h = ui.fonts_mut(|f| f.row_height(&font)).max(12.0);
                        let origin_y = ui.cursor().top();
                        let aura_area = ui.available_rect_before_wrap();

                        let edit_id = Id::unique(("acrux-ed-body", pane.id));
                        let wrap_w = if wrap { avail_w } else { f32::INFINITY };
                        let tokens_ref = t;
                        let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, _wrap_width: f32| {
                            let job = build_editor_layout_job(
                                buf.as_str(),
                                &HighlightOpts {
                                    path: &path_str,
                                    font_size,
                                    wrap_width: wrap_w,
                                    highlight,
                                    query: &query,
                                    match_brace_line,
                                    show_tabs,
                                    tokens: tokens_ref,
                                },
                            );
                            ui.fonts_mut(|f| f.layout_job(job))
                        };

                        let text_layer = ui.painter().layer_id();
                        let text_start = ui.ctx().graphics(|g| g.get(text_layer).map_or(0, |l| l.next_idx().0));
                        let output = egui::TextEdit::multiline(&mut pane.draft)
                            .id(edit_id)
                            .frame(egui::Frame::NONE)
                            .margin(egui::Margin::ZERO)
                            .desired_width(avail_w)
                            .desired_rows(((inner.height() - 20.0) / row_h).floor().max(8.0) as usize)
                            .layouter(&mut layouter)
                            .show(ui);

                        if !keyboard {
                            if output.response.has_focus() {
                                output.response.surrender_focus();
                            }
                        } else if std::mem::take(&mut pane.focus_editor) && is_active {
                            output.response.request_focus();
                        }
                        if output.response.clicked() || output.response.gained_focus() {
                            became_active = true;
                        }

                        // Apply programmatic line jump (from gutter click, :goto, match nav, bracket jump)
                        let mut aura_cursor = output.cursor_range.map(|r| r.primary);
                        if let Some(target_ln) = pane.pending_cursor_line.take() {
                            let char_idx = line_start_char_index(&pane.draft, target_ln);
                            let mut state = output.state.clone();
                            let c = CCursor::new(char_idx);
                            state.cursor.set_char_range(Some(CCursorRange::one(c)));
                            egui::TextEdit::store_state(ui.ctx(), edit_id, state);
                            aura_cursor = Some(c);
                            let target_y = origin_y + (target_ln.saturating_sub(1) as f32) * row_h;
                            ui.scroll_to_rect(
                                // The visible width: a line jump must not scroll sideways.
                                Rect::from_x_y_ranges(ui.clip_rect().x_range(), target_y..=target_y + row_h),
                                Some(Align::Center),
                            );
                        } else if let Some(range) = output.cursor_range {
                            let idx: CharIndex = range.primary.index;
                            let (ln, col) = char_index_to_line_col(&pane.draft, idx.0);
                            pane.active_line = ln;
                            pane.active_col = col;
                        }

                        // Paint active-line orbital aura (halo tracks the text cursor) + extra
                        // multi-cursor line highlights, then move those shapes behind the text.
                        let aura_start = ui.ctx().graphics(|g| g.get(text_layer).map_or(0, |l| l.next_idx().0));
                        let band_area = Rect::from_x_y_ranges(
                            aura_area.left().min(output.response.rect.left())..=aura_area.right().max(output.response.rect.right()),
                            aura_area.y_range(),
                        );
                        let cursor = aura_cursor.unwrap_or_else(|| {
                            CCursor::new(line_col_to_char_index(&pane.draft, pane.active_line, pane.active_col))
                        });
                        let cursor_rect = output.galley.pos_from_cursor(cursor).translate(output.galley_pos.to_vec2());
                        let active_y = (cursor_rect.top(), cursor_rect.bottom().max(cursor_rect.top() + row_h));
                        paint_line_aura(ui, t, band_area, active_y, is_active, Some(cursor_rect.center().x));
                        for &extra_ln in &extra_lines {
                            if extra_ln != pane.active_line {
                                let extra_c = CCursor::new(line_start_char_index(&pane.draft, extra_ln));
                                let extra_r = output.galley.pos_from_cursor(extra_c).translate(output.galley_pos.to_vec2());
                                let extra_y = (extra_r.top(), extra_r.bottom().max(extra_r.top() + row_h));
                                paint_line_aura(ui, t, band_area, extra_y, false, None);
                            }
                        }
                        let aura_end = ui.ctx().graphics(|g| g.get(text_layer).map_or(0, |l| l.next_idx().0));
                        move_shapes_before(ui.ctx(), text_layer, text_start, aura_start, aura_end);

                        if output.response.changed() {
                            let snap = pane.draft.clone();
                            pane.record_edit(&snap);
                        }
                    });
                });
            });
    }

    if notched.is_notched() || notched.bands.len() > 1 {
        fx::clip_shapes_to_bands(ui.ctx(), layer_id, start_idx, &notched.bands);
    }

    became_active
}

fn preview_viewport(inner: Rect, guide_cards: &[Rect]) -> Rect {
    let mut viewport = inner;
    for guide in guide_cards {
        let cutout = guide.expand(GAP + 1.0);
        if viewport.intersects(cutout) {
            if cutout.left() - viewport.left() >= 148.0 {
                viewport.max.x = cutout.left();
            } else {
                viewport.min.y = cutout.bottom().min(viewport.bottom());
            }
        }
    }
    viewport
}

fn show_preview(ui: &mut Ui, pane: &EditorPane, t: &Tokens, height: f32) {
    egui::ScrollArea::vertical()
        .id_salt(("editor-preview-scroll", pane.open_path.as_deref()))
        .max_height(height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let column_width = ui.available_width().min(780.0);
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), 0.0),
                Layout::top_down(Align::Center),
                |ui| {
                    ui.allocate_ui_with_layout(vec2(column_width, 0.0), Layout::top_down(Align::Min), |ui| {
                        egui::Frame::new()
                            .inner_margin(egui::Margin { left: 14, right: 14, top: 6, bottom: 8 })
                            .show(ui, |ui| {
                                ui.set_width((column_width - 28.0).max(0.0));
                                if pane.draft.trim().is_empty() {
                                    ui.label(TEXT.rich("Empty document").color(t.muted));
                                } else {
                                    markdown::show(ui, &pane.draft, true, t);
                                }
                            });
                    });
                },
            );
        });
}

/// Paints Orbit's orbital prompt aura (`fx::selected_line`) behind the visual row `y_range`.
fn paint_line_aura(ui: &Ui, t: &Tokens, area: Rect, y_range: (f32, f32), active: bool, cursor_x: Option<f32>) {
    if area.width() <= 8.0 {
        return;
    }
    let band = Rect::from_min_max(
        pos2(area.left() - 4.0, y_range.0 - 1.5),
        pos2(area.right() + 4.0, y_range.1 + 1.5),
    );
    let clip_rect = ui.clip_rect();
    let visible = band.intersect(clip_rect);
    if visible.height() > 2.0 && visible.width() > 4.0 {
        let fx = Fx::of(ui.ctx());
        let painter = ui.painter().with_clip_rect(clip_rect);
        if active {
            paint_selected_line(&painter, band, t.fx.agent, fx, cursor_x);
            fx.animate(ui.ctx());
        } else {
            paint_inactive_line(&painter, band, t.fx.agent);
        }
    }
}

/// Moves shapes in `from..end` ahead of `to..from` on `layer_id`, preserving each shape's own
/// clip rect so post-layout backgrounds sit behind the text they surround.
fn move_shapes_before(ctx: &egui::Context, layer_id: egui::layers::LayerId, to: usize, from: usize, end: usize) {
    if to >= from || from >= end {
        return;
    }
    ctx.graphics_mut(|g| {
        let list = g.entry(layer_id);
        let mut reordered = Vec::with_capacity(end - to);
        for idx in (from..end).chain(to..from) {
            list.mutate_shape(egui::layers::ShapeIdx(idx), |clipped| {
                reordered.push((clipped.clip_rect, std::mem::replace(&mut clipped.shape, egui::Shape::Noop)));
            });
        }
        for (offset, (clip_rect, shape)) in reordered.into_iter().enumerate() {
            list.mutate_shape(egui::layers::ShapeIdx(to + offset), |clipped| {
                clipped.clip_rect = clip_rect;
                clipped.shape = shape;
            });
        }
    });
}

/// Right-aligned line-number gutter with active-line bold ink and optional `diffgutter` markers.
#[allow(clippy::too_many_arguments)]
fn paint_gutter(
    ui: &mut Ui,
    t: &Tokens,
    lines: usize,
    active_line: usize,
    extra_lines: &[usize],
    diff_marks: &[Option<DiffMark>],
    font_size: f32,
    pane_id: u64,
) -> Option<usize> {
    let shown = lines.clamp(1, super::highlight::MAX_HIGHLIGHT_LINES);
    let mut job = egui::text::LayoutJob::default();
    let normal = TextFormat { font_id: fonts::mono(Weight::W400, font_size), color: t.work.gutter_text, ..Default::default() };
    let current = TextFormat { font_id: fonts::mono(Weight::W700, font_size), color: t.work.gutter_current, ..Default::default() };
    let multi = TextFormat { font_id: fonts::mono(Weight::W700, font_size), color: t.ramp[0], ..Default::default() };
    for n in 1..=shown {
        let fmt = if n == active_line {
            current.clone()
        } else if extra_lines.contains(&n) {
            multi.clone()
        } else {
            normal.clone()
        };
        let s = if n < shown { format!("{n:>4}\n") } else { format!("{n:>4}") };
        job.append(&s, 0.0, fmt);
    }

    let min_w = (font_size * 2.65).max(36.0);
    let slot = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new()
        .inner_margin(egui::Margin { left: 4, right: 8, top: 8, bottom: 8 })
        .show(ui, |ui| {
            ui.set_min_width(min_w);
            ui.add(egui::Label::new(job).selectable(false))
        });
    let rect = inner.response.rect;
    ui.painter().set(
        slot,
        Shape::Vec(vec![
            Shape::rect_filled(rect, 0.0, t.work.gutter),
            Shape::line_segment(
                [pos2(rect.right(), rect.top()), pos2(rect.right(), rect.bottom())],
                Stroke::new(1.0, t.fx.border),
            ),
        ]),
    );

    // Paint git/edit diff gutter marks on the right edge of the gutter (`diffgutter: true`).
    if !diff_marks.is_empty() {
        let content_top = rect.top() + 8.0;
        let content_h = (rect.height() - 16.0).max(1.0);
        let row_h = content_h / (shown as f32);
        let p = ui.painter();
        for (i, mark) in diff_marks.iter().take(shown).enumerate() {
            if let Some(m) = mark {
                let col = match m {
                    DiffMark::Added => t.success,
                    DiffMark::Modified => t.info,
                    DiffMark::DeletedBelow => t.danger,
                };
                let y = content_top + (i as f32) * row_h;
                let bar = Rect::from_min_size(pos2(rect.right() - 3.5, y + 1.0), vec2(2.5, (row_h - 2.0).max(2.0)));
                p.rect_filled(bar, 1.0, col);
            }
        }
    }

    let resp = ui.interact(rect, ui.scope_id().with(("ve-gutter", pane_id)), Sense::click());
    if resp.clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let content_top = rect.top() + 8.0;
        let content_h = (rect.height() - 16.0).max(1.0);
        let row_h = content_h / (shown as f32);
        let idx = ((pos.y - content_top) / row_h).floor().max(0.0) as usize;
        return Some((idx + 1).clamp(1, shown));
    }
    None
}

fn show_command_bar(
    ui: &mut Ui,
    ed: &mut EditorState,
    t: &Tokens,
    base_id: Id,
    demo: bool,
) -> Option<String> {
    let hex_tab = ed.hex_tab;
    let completion = ed.cmd_bar.as_ref().and_then(|b| ed.complete_command(&b.input));
    let history = ed.cmd_history.clone();
    let bar = ed.cmd_bar.as_mut()?;
    let kind = bar.kind;
    let prompt = match kind {
        BarKind::Command => ">",
        BarKind::Shell => "$",
    };
    let hint = match kind {
        BarKind::Command if hex_tab => "command: goto <offset>, find <hex|\"text\">, insert, fill, delete, truncate, text, term (Tab completes)",
        BarKind::Command => "micro command: save, quit, open, goto, find, replace, set, toggle, term, hex (Tab completes)",
        BarKind::Shell => "shell command (runs in file directory)…",
    };

    let mut submit: Option<String> = None;
    let mut cancel = false;

    egui::Frame::new()
        .fill(t.fx.glass_strong)
        .stroke(Stroke::new(1.0, t.line))
        .corner_radius(CornerRadius::same(fx::RADIUS_SM as u8))
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(prompt).font(COMMAND.font_id()).color(t.accent));
                let avail = (ui.available_width() - 40.0).max(80.0);
                let resp = ui.add_sized(
                    vec2(avail, 24.0),
                    egui::TextEdit::singleline(&mut bar.input)
                        .id(base_id.with("cmd-bar"))
                        .hint_text(hint)
                        .font(CODE_LINE.font_id())
                        .text_color(t.text),
                );
                if std::mem::take(&mut bar.focus_requested) {
                    resp.request_focus();
                }
                if resp.has_focus() {
                    let filter = egui::EventFilter { tab: true, vertical_arrows: true, ..Default::default() };
                    ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, filter));
                    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Tab))
                        && let Some(done) = completion.clone()
                    {
                        bar.input = done;
                        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), resp.id) {
                            let end = CCursor::new(bar.input.chars().count());
                            state.cursor.set_char_range(Some(CCursorRange::one(end)));
                            state.store(ui.ctx(), resp.id);
                        }
                    }
                    let step = ui.input_mut(|i| {
                        if i.consume_key(egui::Modifiers::NONE, Key::ArrowUp) {
                            -1
                        } else if i.consume_key(egui::Modifiers::NONE, Key::ArrowDown) {
                            1
                        } else {
                            0
                        }
                    });
                    if step != 0 && !history.is_empty() {
                        let at = match (bar.hist, step) {
                            (None, -1) => Some(history.len() - 1),
                            (Some(i), -1) => Some(i.saturating_sub(1)),
                            (Some(i), _) if i + 1 < history.len() => Some(i + 1),
                            _ => None,
                        };
                        bar.hist = at;
                        bar.input = at.map(|i| history[i].clone()).unwrap_or_default();
                    }
                }
                if ui.input(|i| i.key_pressed(Key::Escape)) {
                    cancel = true;
                } else if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    submit = Some(bar.input.clone());
                }
            });
        });

    if cancel {
        ed.cmd_bar = None;
        ed.active_mut().focus_editor = true;
        return None;
    }
    if let Some(cmd) = submit {
        ed.cmd_bar = None;
        ed.active_mut().focus_editor = true;
        return ed.run_bar_command(kind, &cmd, ui.ctx(), demo);
    }
    None
}

fn show_help_panel(ui: &mut Ui, ed: &mut EditorState, t: &Tokens, height: f32) {
    let mut close = false;
    egui::Frame::new()
        .fill(t.fx.glass_strong)
        .stroke(Stroke::new(1.0, t.border_strong))
        .corner_radius(CornerRadius::same(fx::RADIUS_SM as u8))
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_height(height - 16.0);
            ui.horizontal(|ui| {
                let title = if ed.hex_tab {
                    "Hex keys (commands: Ctrl+E, Tab completes)"
                } else {
                    "Micro keybindings (★ = from your bindings.json)"
                };
                ui.label(TEXT_BOLD.rich(title).color(t.accent));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if TuiKey::new("", KeyLook::Tone(t.muted)).icon(Icon::Close, 11.0).show(ui, t).clicked() {
                        close = true;
                    }
                });
            });
            ui.add_space(4.0);
            egui::ScrollArea::vertical().id_salt("ed-help-scroll").max_height(height - 46.0).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(10.0, 4.0);
                    if ed.hex_tab {
                        for (key, what) in super::hex::HEX_KEYS {
                            ui.label(PATH_VALUE.rich(format!("{key}: {what}")).color(t.text2));
                        }
                    }
                    for entry in ed.bindings.entries.iter().filter(|_| !ed.hex_tab) {
                        let key = entry.key.label();
                        let star = if entry.custom { "★ " } else { "" };
                        let col = if entry.custom { t.accent } else { t.text2 };
                        ui.label(
                            PATH_VALUE.rich(format!("{star}{key}: {}", entry.action.description()))
                                .color(col),
                        );
                    }
                });
            });
        });
    if close {
        ed.help_open = false;
    }
}

/// Floating glass bottom status bar (reuses Orbit's `fx::composer` glass + ribbons + sheen + edge ring).
fn show_status_bar(
    ui: &mut Ui,
    bar_rect: Rect,
    ed: &mut EditorState,
    t: &Tokens,
    frost: Option<fx::Frost>,
    base_id: Id,
) {
    let pane = ed.active();
    let preview = pane.mode == EditorMode::Preview;
    let dirty = pane.is_dirty();
    let total_lines = pane.total_lines();
    let active_line = pane.active_line;
    let active_col = pane.active_col;
    let filetype = pane.filetype();
    let filename = pane.display_name(ed.settings.basename);
    let full_path = pane.open_path.clone().unwrap_or_else(|| "Untitled".to_owned());
    let bracket_info = (!preview).then(|| matching_bracket_line(&pane.draft, active_line)).flatten();
    let wrap = pane.wrap;
    let font_size = pane.font_size;
    let extra_cursors = pane.extra_lines.len();
    let pane_count = ed.panes.len();
    let active_pane = ed.active_pane;

    let left_fmt = ed
        .settings
        .format_status(&ed.settings.statusformatl, &filename, active_line, active_col, dirty, &filetype);
    let right_fmt = ed
        .settings
        .format_status(&ed.settings.statusformatr, &filename, active_line, active_col, dirty, &filetype);

    let env = fx::Env { t: &t.fx, frost, busy: false, launching: false, fx: Fx::of(ui.ctx()) };
    fx::composer(ui.painter(), bar_rect, &env, dirty.then_some(t.line));

    let inner_bar = bar_rect.shrink2(vec2(12.0, 4.0));
    let mut bar_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(inner_bar)
            .layout(Layout::left_to_right(Align::Center)),
    );

    let mut toggle_wrap = false;
    let mut reset_zoom = false;
    let mut clear_cursors = false;
    let mut cycle_split = false;

    egui::ScrollArea::horizontal()
        .id_salt((base_id, "statusbar"))
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(&mut bar_ui, |ui| {
            ui.set_min_height(inner_bar.height());
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 0.0);

                // Micro statusformatl pill (from user's settings.json)
                status_pill(ui, left_fmt.trim(), t.soft[0], t.accent, Some(fade(t.ramp[1], 0.34)), true);

                // Line counter or hex offset pill
                if preview {
                    status_pill(ui, "Preview", fade(t.info, 0.16), t.info, Some(fade(t.info, 0.36)), false);
                } else {
                    let pos_text = if ed.active().mode == EditorMode::Hex {
                        format!("0x{:04X} / {} B", ed.active().hex.cursor, ed.active().hex.bytes.len())
                    } else {
                        format!("Ln {active_line}/{total_lines} · C{active_col}")
                    };
                    status_pill(ui, &pos_text, fade(t.raised, 0.72), t.text2, Some(t.border), true);
                }

                // Matching bracket pill
                if let Some((ch, match_ln)) = bracket_info {
                    let br_col = t.warning;
                    status_pill(
                        ui,
                        &format!("{ch}→L{match_ln}"),
                        fade(br_col, 0.14),
                        br_col,
                        Some(fade(br_col, 0.36)),
                        true,
                    );
                }

                // Multi-cursor pill
                if !preview && extra_cursors > 0
                    && status_pill_button(
                        ui,
                        &format!("{} cursors", extra_cursors + 1),
                        t.soft[0],
                        t.accent,
                        Some(fade(t.ramp[0], 0.42)),
                        true,
                        "Click or press Esc to clear extra cursors",
                    )
                    .clicked()
                {
                    clear_cursors = true;
                }

                // Split pane pill
                if pane_count > 1
                    && status_pill_button(
                        ui,
                        &format!("Split {}/{pane_count}", active_pane + 1),
                        fade(t.info, 0.16),
                        t.info,
                        Some(fade(t.info, 0.40)),
                        true,
                        "Click or press Ctrl+D / Ctrl+A to switch splits",
                    )
                    .clicked()
                {
                    cycle_split = true;
                }

                // Interactive Wrap pill
                let (wrap_bg, wrap_fg, wrap_bd) = if wrap {
                    (fade(t.info, 0.18), t.info, Some(fade(t.info, 0.40)))
                } else {
                    (fade(t.raised, 0.55), t.muted, Some(t.border))
                };
                if !preview && status_pill_button(ui, "Wrap", wrap_bg, wrap_fg, wrap_bd, true, "Toggle line wrap (Alt+Z)").clicked() {
                    toggle_wrap = true;
                }

                // Interactive Zoom pill when zoomed
                if !preview && (font_size - DEFAULT_FONT_SIZE).abs() > 0.25 {
                    let pct = format!("{}%", ((font_size / DEFAULT_FONT_SIZE) * 100.0).round() as i32);
                    if status_pill_button(
                        ui,
                        &pct,
                        t.soft[0],
                        t.accent,
                        Some(fade(t.ramp[0], 0.42)),
                        true,
                        "Reset editor zoom to 100% (Ctrl+0)",
                    )
                    .clicked()
                    {
                        reset_zoom = true;
                    }
                }

                // Micro statusformatr pill + modified state
                let (st_col, st_bg, st_bd) = if dirty {
                    (t.ramp[0], fade(t.ramp[0], 0.14), Some(fade(t.ramp[0], 0.36)))
                } else {
                    (t.text2, fade(t.raised, 0.55), Some(t.border))
                };
                status_pill(ui, right_fmt.trim(), st_bg, st_col, st_bd, true);

                // Full path on the right
                ui.add_space(2.0);
                ui.add(
                    egui::Label::new(
                        PATH_VALUE.rich(&full_path)
                            .color(t.muted),
                    )
                    .truncate(),
                )
                .tip(&full_path);
            });
        });

    if toggle_wrap {
        ed.active_mut().wrap = !wrap;
    }
    if reset_zoom {
        ed.active_mut().reset_zoom();
    }
    if clear_cursors {
        ed.active_mut().clear_extra_cursors();
    }
    if cycle_split {
        ed.next_split();
    }
}

fn status_pill(ui: &mut Ui, text: &str, bg: Color32, fg: Color32, border: Option<Color32>, mono: bool) {
    let style = TextStyle::new(if mono { fonts::Family::Mono } else { fonts::Family::Sans }, Weight::W600, 11.0);
    let g = style.galley(ui, text, fg);
    let (rect, _) = ui.allocate_exact_size(vec2(g.size().x + 14.0, 22.0), Sense::hover());
    let radius = rect.height() / 2.0;
    ui.painter().rect_filled(rect, radius, bg);
    if let Some(bc) = border {
        ui.painter().rect_stroke(rect, radius, Stroke::new(1.0, bc), StrokeKind::Inside);
    }
    ui.painter().galley(rect.center() - g.size() / 2.0, g, fg);
}

fn status_pill_button(
    ui: &mut Ui,
    text: &str,
    bg: Color32,
    fg: Color32,
    border: Option<Color32>,
    mono: bool,
    tip: &str,
) -> Response {
    let style = TextStyle::new(if mono { fonts::Family::Mono } else { fonts::Family::Sans }, Weight::W600, 11.0);
    let g = style.galley(ui, text, fg);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 14.0, 22.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let radius = rect.height() / 2.0;
    let fill = if resp.hovered() { mix(fg, 0.14, bg) } else { bg };
    ui.painter().rect_filled(rect, radius, fill);
    if let Some(bc) = border {
        ui.painter().rect_stroke(rect, radius, Stroke::new(1.0, bc), StrokeKind::Inside);
    }
    ui.painter().galley(rect.center() - g.size() / 2.0, g, fg);
    resp.tip(tip)
}

fn line_start_char_index(text: &str, line_1based: usize) -> usize {
    if line_1based <= 1 {
        return 0;
    }
    let mut line = 1usize;
    for (idx, ch) in text.chars().enumerate() {
        if ch == '\n' {
            line += 1;
            if line == line_1based {
                return idx + 1;
            }
        }
    }
    text.chars().count()
}

fn line_col_to_char_index(text: &str, line_1based: usize, col_1based: usize) -> usize {
    let start = line_start_char_index(text, line_1based);
    let rest_len = text.chars().skip(start).take_while(|&ch| ch != '\n').count();
    start + col_1based.saturating_sub(1).min(rest_len)
}

fn char_index_to_line_col(text: &str, char_idx: usize) -> (usize, usize) {
    let mut line = 1usize;
    let mut col = 1usize;
    for (i, ch) in text.chars().enumerate() {
        if i >= char_idx {
            break;
        }
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}
