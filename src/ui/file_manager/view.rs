//! File manager tab UI, ported from Orbit mobile (`agy-pocket/android-egui/src/file_manager.rs`)
//! and adapted to Acrux's [`Tokens`], [`fx`], and desktop keyboard/arrow navigation.

use std::path::PathBuf;

use egui::text::{CCursor, CCursorRange};
use egui::{
    Align, Color32, CornerRadius, Id, Key, Layout, Modifiers, Rect, Response, Sense, Stroke,
    StrokeKind, Ui, UiBuilder, pos2, vec2,
};

use super::super::tip::Tip;
use super::{CreateKind, FileAction, FileManagerState, open_in_editor_by_default};
use crate::ui::editor::{highlight::leaf_name, is_previewable};
use crate::ui::fx::selected_line::paint_selected_line;
use crate::ui::fx::{self, Fx};
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::paint::{Gradient, fade, gradient_rect, mix};
use crate::ui::style::Tokens;
use crate::ui::typography::{CODE_INLINE, CONTROL, META, TEXT};
use crate::ui::widgets::{self, Btn, R_CTRL};

const GAP: f32 = 8.0;
const SEG_H: f32 = 30.0;
const ROW_H: f32 = 40.0;
/// Width of one file action button (icon only, full row height).
const ACTION_W: f32 = 34.0;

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
    max_width: Option<f32>,
}

impl<'a> TuiKey<'a> {
    fn new(label: &'a str, look: KeyLook) -> Self {
        Self { label, look, icon: None, enabled: true, max_width: None }
    }

    fn icon(mut self, icon: Icon, size: f32) -> Self {
        self.icon = Some((icon, size));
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
        let sense = if !self.enabled { Sense::hover() } else { Sense::click() };
        let (rect, resp) = ui.allocate_exact_size(vec2(w, SEG_H), sense);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, self.enabled, self.label));
        if resp.hovered() && self.enabled {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let o = if self.enabled { 1.0 } else { 0.42 };
        let hover = if self.enabled && resp.hovered() { 1.0 } else { 0.0 };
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

/// Mobile's `.tui-toolbar`: horizontal scrolling strip of action keys.
fn toolbar(ui: &mut Ui, id: Id, left: impl FnOnce(&mut Ui)) {
    let vw = ui.available_width();
    let (outer, _) = ui.allocate_exact_size(vec2(vw, SEG_H), Sense::hover());
    let mut left_ui = ui.new_child(UiBuilder::new().max_rect(outer).layout(Layout::left_to_right(Align::Center)));
    left_ui.set_clip_rect(outer.intersect(ui.clip_rect()));
    left_ui.style_mut().always_scroll_the_only_direction = true;
    egui::ScrollArea::horizontal()
        .id_salt((id, "fm-toolbar"))
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(&mut left_ui, |ui| {
            ui.set_min_height(SEG_H);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                left(ui);
            });
        });
}

/// Draws the File Manager tab inside the body area.
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    fm: &mut FileManagerState,
    recent_files: &[String],
    t: &Tokens,
    frost: Option<fx::Frost>,
    tab_id: u64,
    keyboard_active: bool,
) -> Vec<FileAction> {
    let mut actions = Vec::new();
    let base_id = Id::unique(("acrux-files", tab_id));
    let path_id = base_id.with("files-path");
    let new_item_id = base_id.with("files-new-item");

    let mut go_dir: Option<String> = None;
    let mut go_up = false;
    let mut go_home = false;
    let mut do_refresh = false;
    let mut open_editor: Option<String> = None;
    let mut open_preview: Option<String> = None;
    let mut open_external: Option<String> = None;
    let mut open_terminal: Option<String> = None;
    let mut link_file: Option<String> = None;
    let mut trash_file: Option<String> = None;
    let mut create_req: Option<(CreateKind, String)> = None;

    // Path bar focus and open-in-terminal shortcuts work anywhere in Files mode (even while typing).
    let typing = ui.memory(|m| m.focused().is_some_and(|id| id == path_id || id == new_item_id));
    if keyboard_active {
        let ctrl_l = ui.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND, Key::L) || i.consume_key(Modifiers::CTRL, Key::L)
        });
        let alt_d = ui.input_mut(|i| i.consume_key(Modifiers::ALT, Key::D));
        let alt_t = ui.input_mut(|i| i.consume_key(Modifiers::ALT, Key::T));
        if ctrl_l || alt_d {
            fm.focus_path = true;
            ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
        } else if alt_t {
            open_terminal = Some(fm.cwd.to_string_lossy().into_owned());
            ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
        }
    }

    // Arrow-key & keyboard navigation when the body has focus and no text field is active.
    if keyboard_active && !typing && !fm.focus_path {
        let consume = |key: Key, mods: Modifiers| ui.input_mut(|i| i.consume_key(mods, key));
        let consume_slash = || {
            let key = consume(Key::Slash, Modifiers::NONE) || consume(Key::Slash, Modifiers::SHIFT);
            let mut text = false;
            ui.input_mut(|i| {
                i.events.retain(|e| {
                    if matches!(e, egui::Event::Text(s) if s == "/") {
                        text = true;
                        false
                    } else {
                        true
                    }
                });
            });
            key || text
        };
        let backward_tab = ui.input(|i| i.modifiers.shift) && consume(Key::Tab, Modifiers::SHIFT);
        if backward_tab || consume(Key::ArrowUp, Modifiers::NONE) {
            fm.move_selection(-1);
        } else if consume(Key::Tab, Modifiers::NONE) || consume(Key::ArrowDown, Modifiers::NONE) {
            fm.move_selection(1);
        } else if consume(Key::PageDown, Modifiers::NONE) {
            fm.move_selection(10);
        } else if consume(Key::PageUp, Modifiers::NONE) {
            fm.move_selection(-10);
        } else if consume(Key::Home, Modifiers::NONE) {
            fm.select_first();
        } else if consume(Key::End, Modifiers::NONE) {
            fm.select_last();
        } else if consume(Key::ArrowLeft, Modifiers::NONE)
            || consume(Key::Backspace, Modifiers::NONE)
        {
            go_up = true;
        } else if consume(Key::ArrowRight, Modifiers::NONE)
            || consume(Key::Enter, Modifiers::NONE)
        {
            if let Some((entry, is_dir)) = fm.selected_entry() {
                if is_dir {
                    go_dir = Some(entry.path.clone());
                } else if is_previewable(&entry.path) {
                    open_preview = Some(entry.path.clone());
                } else if open_in_editor_by_default(&entry.path) {
                    open_editor = Some(entry.path.clone());
                } else {
                    open_external = Some(entry.path.clone());
                }
            }
        } else if consume(Key::E, Modifiers::NONE) {
            if let Some((entry, false)) = fm.selected_entry() {
                open_editor = Some(entry.path.clone());
            }
        } else if consume(Key::O, Modifiers::NONE) {
            if let Some((entry, _)) = fm.selected_entry() {
                open_external = Some(entry.path.clone());
            }
        } else if consume(Key::C, Modifiers::NONE) {
            if let Some((entry, false)) = fm.selected_entry() {
                link_file = Some(entry.path.clone());
            }
        } else if consume(Key::Delete, Modifiers::NONE) {
            if let Some((entry, false)) = fm.selected_entry() {
                let p = entry.path.clone();
                if fm.confirm_trash.as_deref() == Some(p.as_str()) {
                    trash_file = Some(p);
                } else {
                    fm.confirm_trash = Some(p);
                }
            }
        } else if consume(Key::N, Modifiers::SHIFT) || consume(Key::M, Modifiers::NONE) {
            fm.creating = Some(CreateKind::Dir);
            fm.new_name.clear();
            fm.focus_new_name = true;
            ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
        } else if consume(Key::N, Modifiers::NONE) {
            fm.creating = Some(CreateKind::File);
            fm.new_name.clear();
            fm.focus_new_name = true;
            ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
        } else if consume(Key::T, Modifiers::SHIFT) {
            let target = match fm.selected_entry() {
                Some((entry, true)) => entry.path.clone(),
                _ => fm.cwd.to_string_lossy().into_owned(),
            };
            open_terminal = Some(target);
            ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
        } else if consume(Key::T, Modifiers::NONE) {
            open_terminal = Some(fm.cwd.to_string_lossy().into_owned());
            ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
        } else if consume(Key::R, Modifiers::NONE) {
            do_refresh = true;
        } else if consume(Key::P, Modifiers::NONE) || consume_slash() {
            fm.focus_path = true;
            ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
        }
    }

    // Toolbar (mobile `.tui-toolbar`: Home, Up, + File, + Folder, Refresh, recent files)
    toolbar(ui, base_id, |ui| {
        if TuiKey::new("Home", KeyLook::Tone(t.info))
            .icon(Icon::Folder, 13.0)
            .show(ui, t)
            .tip("Go to home directory")
            .clicked()
        {
            go_home = true;
        }
        if fm.parent.is_some()
            && TuiKey::new("Up", KeyLook::Tone(t.info))
                .show(ui, t)
                .tip("Parent directory (← / Backspace)")
                .clicked()
        {
            go_up = true;
        }
        for (kind, label, tip) in [
            (CreateKind::File, "File", "New file (N)"),
            (CreateKind::Dir, "Folder", "New folder (Shift+N)"),
        ] {
            let selected = fm.creating == Some(kind);
            let look = if selected { KeyLook::Agent } else { KeyLook::Tone(t.warning) };
            if TuiKey::new(label, look)
                .icon(Icon::Plus, 12.0)
                .show(ui, t)
                .tip(tip)
                .clicked()
            {
                fm.creating = (!selected).then_some(kind);
                fm.new_name.clear();
                fm.focus_new_name = fm.creating.is_some();
            }
        }
        if TuiKey::new("Terminal", KeyLook::Tone(t.success))
            .icon(Icon::Terminal, 13.0)
            .show(ui, t)
            .tip("Open current folder in terminal (T / Alt+T / F5)")
            .clicked()
        {
            open_terminal = Some(fm.cwd.to_string_lossy().into_owned());
        }
        if TuiKey::new("Refresh", KeyLook::Tone(t.muted))
            .icon(Icon::Refresh, 12.0)
            .show(ui, t)
            .tip("Refresh directory (R)")
            .clicked()
        {
            do_refresh = true;
        }
        for path in recent_files.iter().take(3) {
            let selected = fm.selected_entry().is_some_and(|(e, _)| e.path == *path);
            let look = if selected { KeyLook::Agent } else { KeyLook::Tone(t.info) };
            if TuiKey::new(leaf_name(path), look)
                .icon(Icon::File, 12.0)
                .max_width(145.0)
                .show(ui, t)
                .tip(path)
                .clicked()
            {
                if is_previewable(path) {
                    open_preview = Some(path.clone());
                } else if open_in_editor_by_default(path) {
                    open_editor = Some(path.clone());
                } else {
                    open_external = Some(path.clone());
                }
            }
        }
    });

    ui.add_space(GAP);

    // Main work surface (mobile `fx::work_surface`), morphed or shrunk around floating mode guides.
    let surface = ui.available_rect_before_wrap();
    let fx_now = Fx::of(ui.ctx());
    let guide_cards = crate::ui::mode::guide_cards(ui.ctx());
    let fit = crate::ui::mode::guide_fit(ui.ctx());
    let notched = fx::work_surface_fit(
        ui.painter(),
        surface,
        t.work.background,
        t.fx.border,
        frost,
        fx_now,
        &guide_cards,
        GAP,
        fit,
    );

    let agent = [t.ramp[0], t.ramp[1], t.ramp[2]];
    let reveal = std::mem::take(&mut fm.reveal);

    let mut field_escaped = false;

    let layer_id = ui.painter().layer_id();
    let start_idx = ui.ctx().graphics(|g| g.get(layer_id).map_or(0, |l| l.next_idx().0));
    let mut inner_ui = ui.new_child(egui::UiBuilder::new().max_rect(notched.inner));
    inner_ui.set_clip_rect(notched.inner.intersect(ui.clip_rect()));
    egui::Frame::new().inner_margin(egui::Margin::same(10)).show(&mut inner_ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);

        // Path bar + Go
        ui.horizontal(|ui| {
            let go_w = 50.0;
            let avail = (ui.available_width() - go_w - 8.0).max(80.0);
            let (submitted, escaped) = field_input(
                ui,
                path_id,
                &mut fm.path_input,
                "~/projects",
                avail,
                t,
                std::mem::take(&mut fm.focus_path),
                true,
            );
            if submitted {
                go_dir = Some(fm.path_input.trim().to_owned());
                ui.ctx().memory_mut(|m| m.surrender_focus(path_id));
            } else if escaped {
                field_escaped = true;
                fm.path_input = fm.cwd.to_string_lossy().into_owned();
                ui.ctx().memory_mut(|m| m.surrender_focus(path_id));
            }
            let (go_rect, _) = ui.allocate_exact_size(vec2(go_w, 34.0), Sense::hover());
            if widgets::button(ui, go_rect, Btn::Secondary, R_CTRL, None, "Go", true, t).clicked() {
                go_dir = Some(fm.path_input.trim().to_owned());
            }
        });

        // Inline new file / folder creator
        if let Some(kind) = fm.creating {
            ui.horizontal(|ui| {
                let btn_create_w = 68.0;
                let btn_cancel_w = 64.0;
                let avail = (ui.available_width() - btn_create_w - btn_cancel_w - 16.0).max(80.0);
                let hint = if kind == CreateKind::File { "New file name" } else { "New folder name" };
                let (submitted, escaped) = field_input(
                    ui,
                    new_item_id,
                    &mut fm.new_name,
                    hint,
                    avail,
                    t,
                    std::mem::take(&mut fm.focus_new_name),
                    false,
                );
                let can_create = !fm.new_name.trim().is_empty();
                let (create_rect, _) = ui.allocate_exact_size(vec2(btn_create_w, 34.0), Sense::hover());
                let create_clicked =
                    widgets::button(ui, create_rect, Btn::Primary, R_CTRL, None, "Create", can_create, t).clicked();
                let (cancel_rect, _) = ui.allocate_exact_size(vec2(btn_cancel_w, 34.0), Sense::hover());
                let cancel_clicked =
                    widgets::button(ui, cancel_rect, Btn::Ghost, R_CTRL, None, "Cancel", true, t).clicked();

                if (create_clicked || submitted) && can_create {
                    create_req = Some((kind, fm.new_name.trim().to_owned()));
                    ui.ctx().memory_mut(|m| m.surrender_focus(new_item_id));
                } else if cancel_clicked || escaped {
                    field_escaped |= escaped;
                    fm.creating = None;
                    fm.new_name.clear();
                    ui.ctx().memory_mut(|m| m.surrender_focus(new_item_id));
                }
            });
        }

        if !fm.dir_error.is_empty() {
            ui.label(TEXT.rich(&fm.dir_error).color(t.danger));
        }

        // Reserve space at the bottom for the keyboard hint strip
        let hint_h = 20.0;
        let list_h = (ui.available_height() - hint_h - 6.0).max(40.0);

        egui::ScrollArea::vertical()
            .id_salt((base_id, "file-manager-entries"))
            .max_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;

                if fm.dirs.is_empty() && fm.files.is_empty() {
                    let g = TEXT.galley(
                        ui,
                        "Empty folder.",
                        t.muted,
                    );
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
                    ui.painter().galley(pos2(r.left() + 8.0, r.center().y - g.size().y / 2.0), g, t.muted);
                    return;
                }

                // Directories
                for (i, d) in fm.dirs.iter().enumerate() {
                    let selected = i == fm.selected_idx;
                    ui.push_id(&d.path, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let row = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), ROW_H));
                            if selected {
                                paint_selected_line(ui.painter(), row, agent, fx_now, None);
                                fx_now.animate(ui.ctx());
                                if reveal {
                                    ui.scroll_to_rect(row, None);
                                }
                            }
                            let entry_width =
                                (ui.available_width() - (ACTION_W + ui.spacing().item_spacing.x)).max(60.0);
                            ui.allocate_ui(vec2(entry_width, ROW_H), |ui| {
                                ui.set_width(entry_width);
                                if entry_row(ui, t, &d.path, &d.name, true, selected).clicked() {
                                    fm.selected_idx = i;
                                    go_dir = Some(d.path.clone());
                                }
                            });
                            let tip = format!("Open {} in terminal (Shift+T)", d.name);
                            if action_button(ui, t, Icon::Terminal, &tip, t.text2, true) {
                                fm.selected_idx = i;
                                open_terminal = Some(d.path.clone());
                            }
                        });
                    });
                }

                // Files
                let dir_count = fm.dirs.len();
                for (fi, f) in fm.files.iter().enumerate() {
                    let idx = dir_count + fi;
                    let selected = idx == fm.selected_idx;
                    ui.push_id(&f.path, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let row = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), ROW_H));
                            if selected {
                                paint_selected_line(ui.painter(), row, agent, fx_now, None);
                                fx_now.animate(ui.ctx());
                                if reveal {
                                    ui.scroll_to_rect(row, None);
                                }
                            }
                            let confirming = fm.confirm_trash.as_deref() == Some(f.path.as_str());
                            let entry_width =
                                (ui.available_width() - 4.0 * (ACTION_W + ui.spacing().item_spacing.x)).max(60.0);
                            ui.allocate_ui(vec2(entry_width, ROW_H), |ui| {
                                ui.set_width(entry_width);
                                if entry_row(ui, t, &f.path, &f.name, false, selected).clicked() {
                                    fm.selected_idx = idx;
                                    if is_previewable(&f.path) {
                                        open_preview = Some(f.path.clone());
                                    } else if open_in_editor_by_default(&f.path) {
                                        open_editor = Some(f.path.clone());
                                    } else {
                                        open_external = Some(f.path.clone());
                                    }
                                }
                            });

                            let plain = t.text2;
                            let tip = format!("Open {} in default app (O)", f.name);
                            if action_button(ui, t, Icon::External, &tip, plain, true) {
                                fm.selected_idx = idx;
                                open_external = Some(f.path.clone());
                            }
                            let tip = format!("Link {} to chat (C)", f.name);
                            if action_button(ui, t, Icon::Send, &tip, plain, true) {
                                fm.selected_idx = idx;
                                link_file = Some(f.path.clone());
                            }
                            let tip = format!("Edit {} (E)", f.name);
                            if action_button(ui, t, Icon::Pencil, &tip, plain, true) {
                                fm.selected_idx = idx;
                                open_editor = Some(f.path.clone());
                            }
                            let (icon, tint, tip) = if confirming {
                                (Icon::Check, t.danger, format!("Confirm moving {} to Trash", f.name))
                            } else {
                                (Icon::Trash, plain, format!("Move {} to .orbit-trash (Del)", f.name))
                            };
                            if action_button(ui, t, icon, &tip, tint, true) {
                                fm.selected_idx = idx;
                                if confirming {
                                    trash_file = Some(f.path.clone());
                                } else {
                                    fm.confirm_trash = Some(f.path.clone());
                                }
                            }
                        });
                    });
                }
            });

        // Subtle keyboard hint footer
        let (hint_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), hint_h), Sense::hover());
        let count_text = format!("{} folders · {} files", fm.dirs.len(), fm.files.len());
        let keys_text = "↑↓ move · →/Enter open · ←/Bksp up · P path · T/Shift+T term · E edit · O app · C link · Del trash · N new";
        let left_g = META.galley_ellipsized(ui, keys_text, t.muted, (hint_rect.width() - 140.0).max(40.0));
        ui.painter().galley(
            pos2(hint_rect.left() + 4.0, hint_rect.center().y - left_g.size().y / 2.0),
            left_g,
            t.muted,
        );
        let right_g = META.galley(ui, &count_text, t.muted);
        if hint_rect.width() > 260.0 {
            ui.painter().galley(
                pos2(hint_rect.right() - right_g.size().x - 4.0, hint_rect.center().y - right_g.size().y / 2.0),
                right_g,
                t.muted,
            );
        }
    });
    if notched.is_notched() || notched.bands.len() > 1 {
        fx::clip_shapes_to_bands(ui.ctx(), layer_id, start_idx, &notched.bands);
    }

    if keyboard_active && !field_escaped && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        fm.confirm_trash = None;
        fm.creating = None;
    }

    // Apply deferred actions
    if let Some(path) = trash_file {
        match fm.trash_item(&path) {
            Ok(msg) => actions.push(FileAction::Toast(msg)),
            Err(err) => {
                fm.dir_error = err.clone();
                actions.push(FileAction::Toast(err));
            }
        }
    } else if let Some(dir) = open_terminal {
        fm.confirm_trash = None;
        actions.push(FileAction::OpenTerminal(PathBuf::from(dir)));
    } else if let Some(path) = open_external {
        fm.confirm_trash = None;
        actions.push(FileAction::OpenExternal(PathBuf::from(path)));
    } else if let Some(path) = link_file {
        fm.confirm_trash = None;
        actions.push(FileAction::LinkToChat(path));
    } else if let Some(path) = open_preview {
        fm.confirm_trash = None;
        actions.push(FileAction::OpenPreview(PathBuf::from(path)));
    } else if let Some(path) = open_editor {
        fm.confirm_trash = None;
        actions.push(FileAction::OpenEditor(PathBuf::from(path)));
    } else if let Some((kind, name)) = create_req {
        match fm.create_item(kind, &name) {
            Ok(created) => {
                let what = if kind == CreateKind::File { "Created file" } else { "Created folder" };
                actions.push(FileAction::Toast(format!("{what} {}", leaf_name(&created.to_string_lossy()))));
            }
            Err(err) => {
                fm.dir_error = err.clone();
                actions.push(FileAction::Toast(err));
            }
        }
    } else if go_home {
        fm.go_home();
    } else if go_up {
        fm.go_up();
    } else if do_refresh {
        fm.refresh();
    } else if let Some(dir) = go_dir {
        fm.browse_str(&dir);
    }

    actions
}

/// Styled single-line input box matching mobile's `field_box`. Returns `(submitted, escaped)`.
#[allow(clippy::too_many_arguments)]
fn field_input(
    ui: &mut Ui,
    id: Id,
    text: &mut String,
    hint: &str,
    width: f32,
    t: &Tokens,
    request_focus: bool,
    select_all: bool,
) -> (bool, bool) {
    let focused = ui.ctx().memory(|m| m.focused() == Some(id));
    let enter = focused && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));

    let (rect, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
    let stroke = if focused { t.accent } else { t.border };
    ui.painter().rect(
        rect,
        CornerRadius::same(R_CTRL as u8),
        t.raised,
        Stroke::new(1.0, stroke),
        StrokeKind::Inside,
    );

    let inner = rect.shrink2(vec2(10.0, 6.0));
    let resp = ui.put(
        inner,
        egui::TextEdit::singleline(text)
            .id(id)
            .hint_text(hint)
            .font(CODE_INLINE.font_id())
            .text_color(t.text)
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .desired_width(inner.width()),
    );
    // egui surrenders text-edit focus on Escape before `ui` runs, so check `lost_focus()` too.
    let escape = (focused || resp.lost_focus()) && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    if request_focus {
        resp.request_focus();
        if select_all {
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(text.chars().count()))));
            egui::TextEdit::store_state(ui.ctx(), id, state);
        }
    }
    (enter, escape)
}

/// A bare icon action on a file row; `label` is its tooltip and accessible name.
fn action_button(ui: &mut Ui, t: &Tokens, icon: Icon, label: &str, tint: Color32, enabled: bool) -> bool {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(ACTION_W, ROW_H), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    if enabled && (resp.hovered() || resp.is_pointer_button_down_on()) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        ui.painter()
            .rect_filled(rect, CornerRadius::same(fx::RADIUS_SM as u8), t.hover);
    }
    let tint = if enabled { tint } else { tint.gamma_multiply(0.42) };
    paint_icon(ui.painter(), icon, rect.center(), 16.0, tint);
    resp.tip(label).clicked()
}

fn entry_row(ui: &mut Ui, t: &Tokens, id: &str, name: &str, is_dir: bool, selected: bool) -> Response {
    ui.push_id(id, |ui| {
        let w = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, name));
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if !selected && (resp.hovered() || resp.is_pointer_button_down_on()) {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(fx::RADIUS_SM as u8), t.hover);
        }

        // Left icon
        let icon_c = pos2(rect.left() + 17.0, rect.center().y);
        let (icon, tint) = if is_dir {
            (Icon::Folder, t.ramp[0])
        } else {
            (Icon::File, t.warning)
        };
        paint_icon(ui.painter(), icon, icon_c, 14.0, tint);

        // Right chevron for folders
        let mut right_edge = rect.right() - 10.0;
        if is_dir {
            paint_icon(
                ui.painter(),
                Icon::ChevronRight,
                pos2(right_edge - 6.0, rect.center().y),
                12.0,
                t.muted,
            );
            right_edge -= 18.0;
        }

        // Entry name (mono 13.0)
        let fg = if selected || is_dir { t.text } else { t.text2 };
        let text_left = rect.left() + 34.0;
        let text_max = (right_edge - text_left).max(24.0);
        let ng = CODE_INLINE.galley_ellipsized(ui, name, fg, text_max);
        ui.painter().galley(pos2(text_left, rect.center().y - ng.size().y / 2.0), ng, fg);
        resp
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orbit::config::ThemeMode;
    use crate::orbit::theme::Theme;
    use egui::{Event, Pos2, RawInput};

    fn run_frame(ctx: &egui::Context, fm: &mut FileManagerState, t: &Tokens, events: Vec<Event>) -> Vec<FileAction> {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 600.0))),
            events,
            ..Default::default()
        };
        let mut actions = Vec::new();
        ctx.run_ui(input, |ui| {
            actions = show(ui, fm, &[], t, None, 1, true);
        })
        .textures_delta
        .clear();
        actions
    }

    fn key_event(key: Key, modifiers: Modifiers) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    #[test]
    fn keyboard_shortcuts_focus_select_submit_and_escape_path_bar() {
        let ctx = egui::Context::default();
        let theme = Theme::load(ThemeMode::Dark);
        let t = Tokens::build(&theme, None, 0.0, 1.0);
        let mut fm = FileManagerState::demo();
        let path_id = Id::unique(("acrux-files", 1u64)).with("files-path");

        // Initial frame to mount widgets.
        run_frame(&ctx, &mut fm, &t, Vec::new());
        assert_ne!(ctx.memory(|m| m.focused()), Some(path_id));

        // `P` focuses the path bar without inserting "p", and selects all text.
        run_frame(&ctx, &mut fm, &t, vec![key_event(Key::P, Modifiers::NONE), Event::Text("p".to_owned())]);
        assert_eq!(ctx.memory(|m| m.focused()), Some(path_id));
        assert_eq!(fm.path_input, "~/projects/acrux");

        // Typing replaces the selected path and Enter navigates + surrenders focus.
        run_frame(&ctx, &mut fm, &t, vec![Event::Text("~/projects/acrux/src".to_owned())]);
        assert_eq!(fm.path_input, "~/projects/acrux/src");
        run_frame(&ctx, &mut fm, &t, vec![key_event(Key::Enter, Modifiers::NONE)]);
        assert_eq!(fm.cwd, PathBuf::from("~/projects/acrux/src"));
        assert_ne!(ctx.memory(|m| m.focused()), Some(path_id));

        // `/` (even via Shift-produced Text("/") on non-US layouts) focuses path bar cleanly.
        run_frame(&ctx, &mut fm, &t, vec![Event::Text("/".to_owned())]);
        assert_eq!(ctx.memory(|m| m.focused()), Some(path_id));
        assert_eq!(fm.path_input, "~/projects/acrux/src");

        // Typing something and pressing Escape restores cwd and surrenders focus.
        run_frame(&ctx, &mut fm, &t, vec![Event::Text("/bogus".to_owned())]);
        assert_eq!(fm.path_input, "/bogus");
        run_frame(&ctx, &mut fm, &t, vec![key_event(Key::Escape, Modifiers::NONE)]);
        assert_eq!(fm.path_input, "~/projects/acrux/src");
        assert_ne!(ctx.memory(|m| m.focused()), Some(path_id));

        // Ctrl+L and Alt+D both focus the path bar and are claimed by `handles_key`.
        let ctrl = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
        assert!(fm.handles_key(Key::L, ctrl));
        assert!(fm.handles_key(Key::D, Modifiers::ALT));
        assert!(fm.handles_key(Key::P, Modifiers::NONE));
        assert!(fm.handles_key(Key::Slash, Modifiers::NONE));

        run_frame(&ctx, &mut fm, &t, vec![key_event(Key::L, ctrl)]);
        assert_eq!(ctx.memory(|m| m.focused()), Some(path_id));
        run_frame(&ctx, &mut fm, &t, vec![key_event(Key::Escape, Modifiers::NONE)]);
        assert_ne!(ctx.memory(|m| m.focused()), Some(path_id));

        run_frame(&ctx, &mut fm, &t, vec![key_event(Key::D, Modifiers::ALT)]);
        assert_eq!(ctx.memory(|m| m.focused()), Some(path_id));
    }

    #[test]
    fn terminal_shortcuts_open_current_and_selected_directories() {
        let ctx = egui::Context::default();
        let theme = Theme::load(ThemeMode::Dark);
        let t = Tokens::build(&theme, None, 0.0, 1.0);
        let mut fm = FileManagerState::demo();

        assert!(fm.handles_key(Key::T, Modifiers::NONE));
        assert!(fm.handles_key(Key::T, Modifiers::SHIFT));
        assert!(fm.handles_key(Key::T, Modifiers::ALT));

        run_frame(&ctx, &mut fm, &t, Vec::new());

        // `T` opens the current directory (`fm.cwd`), even when a subfolder is highlighted.
        let actions = run_frame(&ctx, &mut fm, &t, vec![key_event(Key::T, Modifiers::NONE), Event::Text("t".to_owned())]);
        assert_eq!(actions, vec![FileAction::OpenTerminal(PathBuf::from("~/projects/acrux"))]);

        // `Shift+T` opens the highlighted subfolder (`src`).
        fm.selected_idx = fm.dirs.iter().position(|d| d.name == "src").unwrap();
        let actions = run_frame(&ctx, &mut fm, &t, vec![key_event(Key::T, Modifiers::SHIFT), Event::Text("T".to_owned())]);
        assert_eq!(actions, vec![FileAction::OpenTerminal(PathBuf::from("~/projects/acrux/src"))]);

        // When a file is highlighted, `Shift+T` falls back to `fm.cwd`.
        fm.selected_idx = fm.dirs.len();
        let actions = run_frame(&ctx, &mut fm, &t, vec![key_event(Key::T, Modifiers::SHIFT)]);
        assert_eq!(actions, vec![FileAction::OpenTerminal(PathBuf::from("~/projects/acrux"))]);

        // `Alt+T` opens `fm.cwd` even while the path bar has keyboard focus.
        run_frame(&ctx, &mut fm, &t, vec![key_event(Key::P, Modifiers::NONE)]);
        let actions = run_frame(&ctx, &mut fm, &t, vec![key_event(Key::T, Modifiers::ALT)]);
        assert_eq!(actions, vec![FileAction::OpenTerminal(PathBuf::from("~/projects/acrux"))]);
    }
}
