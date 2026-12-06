//! Terminal tab UI, ported from Orbit mobile (`agy-pocket/android-egui/src/terminal.rs`)
//! without custom shell rice and with direct desktop keyboard input (no mobile composer bar).

use super::Shell;
use std::sync::Arc;

use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align, Color32, CornerRadius, FontId, Id, Key, Layout, Modifiers, Pos2, Rect, Response, Sense,
    Stroke, StrokeKind, TextFormat, Ui, UiBuilder, pos2, vec2,
};

use super::prompt::{
    PROMPT_BODY, PROMPT_CHEVRON, PROMPT_CONTEXT, PROMPT_PAD_X, active_prompt_line, is_prompt_separator,
    paint_prompt_separator, past_prompt_lines, prompt_band_rect,
};
use super::wrap;
use super::{FONT_SIZE, LINE_HEIGHT, TerminalState, TerminalStatus};
use crate::ui::fonts::{self, Weight};
use crate::ui::fx::selected_line::{paint_inactive_line, paint_selected_line_busy};
use crate::ui::fx::{self, BoxShadow, Ease, Fx};
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::paint::{Gradient, fade, gradient_rect, lerp, mix};
use crate::ui::style::Tokens;
use crate::ui::typography::{CODE, CODE_LINE, CONTROL};

/// Gap between the `.tui-toolbar` and the `.tui-window` (shared with the app tab).
pub(crate) const GAP: f32 = 8.0;
/// `.tui-key` height.
pub(crate) const KEY_H: f32 = 30.0;

/// `.tui-key`'s two looks: the agent gradient, or glass tinted with a tone.
#[derive(Debug, Clone, Copy)]
pub(crate) enum KeyLook {
    Agent,
    Tone(Color32),
}

/// A `.tui-key` (copied from Orbit mobile's `terminal.rs`); the app tab's toolbar uses it too.
pub(crate) struct TuiKey<'a> {
    label: &'a str,
    look: KeyLook,
    icon: Option<(Icon, f32)>,
    enabled: bool,
    clickable: bool,
}

impl<'a> TuiKey<'a> {
    pub(crate) fn new(label: &'a str, look: KeyLook) -> Self {
        Self { label, look, icon: None, enabled: true, clickable: true }
    }

    pub(crate) fn icon(mut self, icon: Icon, size: f32) -> Self {
        self.icon = Some((icon, size));
        self
    }

    pub(crate) fn enabled(mut self, yes: bool) -> Self {
        self.enabled = yes;
        self
    }

    pub(crate) fn static_label(mut self) -> Self {
        self.clickable = false;
        self
    }

    fn lead(&self) -> f32 {
        match self.icon {
            Some((_, s)) if !self.label.is_empty() => s + 4.0,
            Some((_, s)) => s,
            None => 0.0,
        }
    }

    pub(crate) fn width(&self, ui: &Ui) -> f32 {
        let g = CONTROL.galley(ui, self.label, Color32::WHITE);
        (26.0 + self.lead() + g.size().x).max(KEY_H).ceil()
    }

    pub(crate) fn show(self, ui: &mut Ui, t: &Tokens) -> Response {
        let w = self.width(ui);
        let sense = if self.enabled && self.clickable { Sense::click() } else { Sense::hover() };
        let (rect, resp) = ui.allocate_exact_size(vec2(w, KEY_H), sense);
        let role = if self.clickable { egui::Role::Button } else { egui::Role::Label };
        resp.widget_info(|| egui::WidgetInfo::labeled(role, self.enabled, self.label));
        if !ui.is_rect_visible(rect) {
            return resp;
        }
        let interactive = self.enabled && self.clickable;
        if resp.hovered() && interactive {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let ctx = ui.ctx().clone();
        let hover = fx::tween(&ctx, resp.id.with("hover"), if interactive && resp.hovered() { 1.0 } else { 0.0 }, 0.18, Ease::STANDARD);
        let pressed = interactive && resp.is_pointer_button_down_on();
        let press = fx::tween(&ctx, resp.id.with("press"), if pressed { 1.0 } else { 0.0 }, 0.18, Ease::STANDARD);
        // `:active { transform: scale(0.96) }` (copied from Orbit mobile's `terminal.rs` `TuiKey::show`)
        let r = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.04 * press));
        let radius = 16.0_f32.min(r.height() / 2.0);
        let o = if self.enabled { 1.0 } else { 0.42 };
        let p = ui.painter();
        let fg = match self.look {
            KeyLook::Agent => {
                if self.enabled {
                    fx::box_shadows(p, r, radius, &[BoxShadow::new(0.0, 4.0, 14.0, 0.0, fade(t.fx.agent[1], 0.30))]);
                }
                let scale = 1.0 + 0.12 * hover;
                let brighten = |c: Color32| {
                    let f = |v: u8| ((v as f32 * scale).round() as u32).min(255) as u8;
                    Color32::from_rgba_unmultiplied(f(c.r()), f(c.g()), f(c.b()), c.a())
                };
                let fill = Gradient::even(120.0, &[brighten(t.fill[0]), brighten(t.fill[1])]).gamma_multiply(o);
                gradient_rect(p, r, radius, &fill);
                if self.enabled {
                    let (pr, pc) = fx::padding_box(r, radius, 1.0);
                    fx::inset_highlight(p, pr, pc, 1.0, Color32::from_white_alpha(51));
                }
                t.on_fill
            }
            KeyLook::Tone(tone) => {
                let glass = Gradient::even(150.0, &t.fx.glass_grad).gamma_multiply(o);
                gradient_rect(p, r, radius, &glass);
                let tint = Gradient::new(
                    135.0,
                    &[
                        (0.0, fade(tone, (0.16 + 0.10 * hover) * o)),
                        (1.0, fade(tone, (0.12 + 0.08 * hover) * o)),
                    ],
                );
                gradient_rect(p, r, radius, &tint);
                p.rect_stroke(
                    r,
                    radius,
                    Stroke::new(1.0, mix(tone, 0.34, t.fx.border).gamma_multiply(o)),
                    StrokeKind::Inside,
                );
                mix(tone, 0.70, t.text)
            }
        };
        let fg = fg.gamma_multiply(o);
        let max_text = (w - 24.0 - self.lead()).max(8.0);
        let g = CONTROL.galley_ellipsized(ui, self.label, fg, max_text);
        let content = self.lead() + g.size().x;
        let mut x = r.center().x - content / 2.0;
        if let Some((icon, size)) = self.icon {
            paint_icon(p, icon, pos2(x + size / 2.0, r.center().y), size, fg);
            x += size + 4.0;
        }
        if !self.label.is_empty() {
            p.galley(pos2(x, r.center().y - g.size().y / 2.0), g, fg);
        }
        resp
    }
}

/// `.tui-toolbar`: horizontal scroll on the left with a pinned right-aligned action.
pub(crate) fn toolbar<R>(
    ui: &mut Ui,
    id: Id,
    right_w: f32,
    left: impl FnOnce(&mut Ui),
    right: impl FnOnce(&mut Ui) -> R,
) -> R {
    toolbar_in(ui, id, ui.available_width(), right_w, left, right)
}

fn toolbar_in<R>(
    ui: &mut Ui,
    id: Id,
    width: f32,
    right_w: f32,
    left: impl FnOnce(&mut Ui),
    right: impl FnOnce(&mut Ui) -> R,
) -> R {
    let vw = width.min(ui.available_width()).max(right_w.min(ui.available_width()));
    let (outer, _) = ui.allocate_exact_size(vec2(vw, KEY_H), Sense::hover());
    let right_rect = Rect::from_min_size(
        pos2((outer.right() - right_w).max(outer.left()), outer.top()),
        vec2(right_w.min(vw), KEY_H),
    );
    let left_rect = Rect::from_min_max(outer.min, pos2((right_rect.left() - 6.0).max(outer.left()), outer.bottom()));

    let mut left_ui = ui.new_child(UiBuilder::new().max_rect(left_rect).layout(Layout::left_to_right(Align::Center)));
    left_ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
    left_ui.style_mut().always_scroll_the_only_direction = true;
    egui::ScrollArea::horizontal()
        .id_salt((id, "term-toolbar"))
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

/// Draws the Terminal tab inside the body area.
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    term: &mut TerminalState,
    t: &Tokens,
    frost: Option<fx::Frost>,
    tab_id: u64,
    copy_on_select: bool,
    keyboard_active: bool,
) -> Option<String> {
    let mut toast: Option<String> = None;
    term.poll(t.work.background, t.work.terminal_text);

    let area = ui.available_rect_before_wrap();
    let base_id = Id::unique(("acrux-terminal", tab_id));
    let window_id = base_id.with("tui-window");
    let running = matches!(term.status, TerminalStatus::Running);
    let shell_label = term.shell_name().to_owned();

    // 1. `.tui-toolbar`: shell type, zoom (A− / % / A+), and Restart pinned right.
    let guide_cards = crate::ui::mode::guide_cards(ui.ctx());
    let restart_key = TuiKey::new("Restart", KeyLook::Tone(t.warning)).enabled(!term.demo);
    let restart_w = restart_key.width(ui);
    let bar_w = fx::toolbar_width(area, area.top(), KEY_H, restart_w + 76.0, &guide_cards, GAP);
    let restart_clicked = toolbar_in(
        ui,
        base_id,
        bar_w,
        restart_w,
        |ui| {
            TuiKey::new(&shell_label, KeyLook::Agent)
                .icon(Icon::Terminal, 13.0)
                .static_label()
                .show(ui, t)
                .on_hover_text(term.cwd());
            if TuiKey::new("A−", KeyLook::Tone(t.accent))
                .show(ui, t)
                .on_hover_text("Zoom out terminal text (Alt+Shift+-)")
                .clicked()
            {
                term.zoom_by(-1.0);
                term.focus_requested = true;
            }
            if (term.font_size - FONT_SIZE).abs() > 0.25 {
                let pct = format!("{}%", ((term.font_size / FONT_SIZE) * 100.0).round() as i32);
                if TuiKey::new(&pct, KeyLook::Agent)
                    .show(ui, t)
                    .on_hover_text("Reset terminal zoom to 100% (Alt+Shift+0)")
                    .clicked()
                {
                    term.reset_zoom();
                    term.focus_requested = true;
                }
            }
            if TuiKey::new("A+", KeyLook::Tone(t.accent))
                .show(ui, t)
                .on_hover_text("Zoom in terminal text (Alt+Shift+=)")
                .clicked()
            {
                term.zoom_by(1.0);
                term.focus_requested = true;
            }
        },
        |ui| restart_key.show(ui, t).on_hover_text("Restart the shell").clicked(),
    );

    if restart_clicked {
        let ctx = ui.ctx().clone();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || ctx.request_repaint());
        term.restart(wake);
        toast = Some("Shell restarted".to_owned());
    }

    // 2. `.tui-window` (fills the rest of the tab; direct keyboard input, no mobile composer)
    let top = area.top() + KEY_H + GAP;
    let win = Rect::from_min_max(pos2(area.left(), top), pos2(area.right(), area.bottom().max(top)));
    if let Some(msg) = show_window(
        ui,
        term,
        t,
        frost,
        win,
        window_id,
        running,
        copy_on_select,
        keyboard_active,
        &guide_cards,
    ) {
        toast = Some(msg);
    }
    toast
}

#[allow(clippy::too_many_arguments)]
fn show_window(
    ui: &mut Ui,
    term: &mut TerminalState,
    t: &Tokens,
    frost: Option<fx::Frost>,
    win: Rect,
    window_id: Id,
    running: bool,
    copy_on_select: bool,
    keyboard_active: bool,
    guide_cards: &[Rect],
) -> Option<String> {
    let mut toast: Option<String> = None;
    if win.height() <= 18.0 {
        return None;
    }
    let fx_now = Fx::of(ui.ctx());
    let fit = crate::ui::mode::guide_fit(ui.ctx());
    let notched = fx::work_surface_fit(
        ui.painter(),
        win,
        t.work.background,
        t.fx.border,
        frost,
        fx_now,
        guide_cards,
        GAP,
        fit,
    );
    let surface = notched.outer(win);
    let resp = ui.interact(surface, window_id, Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Terminal"));

    if !keyboard_active {
        if resp.has_focus() {
            resp.surrender_focus();
        }
    } else if term.focus_requested || resp.clicked() || resp.drag_started() || !resp.has_focus() {
        term.focus_requested = false;
        resp.request_focus();
    }
    let focused = keyboard_active && resp.has_focus();

    let host = notched.inner.shrink(8.0);

    let font = fonts::mono(Weight::W400, term.font_size);
    let bold = fonts::mono(Weight::W700, term.font_size);
    let (cell_w, cell_h) = ui.fonts_mut(|f| {
        let w = f.glyph_width(&font, 'W').max(5.0);
        let h = (f.row_height(&font).ceil() * LINE_HEIGHT).floor().max(11.0);
        (w, h)
    });
    let tui_active = wrap::is_tui(term.parser.screen());
    let wrap_slots = if notched.is_notched() && !tui_active {
        wrap::build_slots(&notched, cell_w, cell_h, 8.0)
    } else {
        Vec::new()
    };
    let use_wrapped = !wrap_slots.is_empty();
    let (cols, rows) = if use_wrapped {
        let max_cols = wrap_slots.iter().map(|s| s.cols).max().unwrap_or(1) as u16;
        (max_cols, wrap_slots.len().max(2) as u16)
    } else {
        (
            ((host.width() - PROMPT_PAD_X) / cell_w).floor().max(1.0) as u16,
            (host.height() / cell_h).floor().max(1.0) as u16,
        )
    };
    term.update_size(cols, rows);

    // Zoom with Ctrl+scroll / pinch while hovering.
    if resp.hovered() || resp.is_pointer_button_down_on() {
        let z = ui.input(|i| i.zoom_delta());
        if (z - 1.0).abs() > 0.01 {
            term.font_size = (term.font_size * z).clamp(8.0, 24.0);
        }
    }

    // Mouse wheel scrollback.
    if resp.hovered() {
        let dy = ui.input(|i| i.smooth_scroll_delta.y);
        if dy != 0.0 {
            term.scroll_pixels += dy;
            let lines = (term.scroll_pixels / cell_h).trunc() as isize;
            term.scroll_pixels -= lines as f32 * cell_h;
            term.adjust_scrollback(lines);
        }
    }

    // Mouse drag selection on desktop.
    let cell_at = |pos: Pos2, screen: &vt100::Screen| -> (u16, u16) {
        if use_wrapped {
            let active = active_prompt_line(screen, true);
            let mut prompts: Vec<(u16, u16)> = past_prompt_lines(screen).collect();
            if let Some(a) = active
                && !prompts.contains(&a)
            {
                prompts.push(a);
            }
            let wrapped = wrap::layout_wrapped(screen, &wrap_slots, &prompts, active);
            if let Some(cell) = wrapped.cell_at(pos, cell_w, cell_h) {
                return cell;
            }
        }
        let r = ((pos.y - host.top()) / cell_h).floor().clamp(0.0, f32::from(term.rows.saturating_sub(1))) as u16;
        let pad = if !screen.alternate_screen()
            && active_prompt_line(screen, true).is_some_and(|(s, e)| r >= s && r <= e)
        {
            PROMPT_PAD_X
        } else {
            0.0
        };
        let c = ((pos.x - host.left() - pad) / cell_w).floor().clamp(0.0, f32::from(term.cols.saturating_sub(1))) as u16;
        (r, c)
    };
    if resp.drag_started_by(egui::PointerButton::Primary)
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let p = cell_at(pos, term.parser.screen());
        term.selection = Some((p, p));
        term.selecting = true;
    } else if term.selecting && resp.dragged_by(egui::PointerButton::Primary)
        && let Some(pos) = resp.interact_pointer_pos()
        && let Some((start, _)) = term.selection
    {
        let p = cell_at(pos, term.parser.screen());
        term.selection = Some((start, p));
    } else if term.selecting && resp.drag_stopped() {
        term.selecting = false;
        if copy_on_select && let Some(text) = term.selected_text() {
            ui.ctx().copy_text(text);
        }
    } else if resp.clicked() {
        term.selection = None;
    }

    // Right-click context menu (Copy / Paste / Clear / Restart).
    let mut want_paste = false;
    let mut want_clear = false;
    let mut want_restart = false;
    let has_sel = term.selected_text().is_some();
    resp.context_menu(|ui| {
        if ui.add_enabled(has_sel, egui::Button::new("Copy")).clicked() {
            if let Some(text) = term.selected_text() {
                ui.ctx().copy_text(text);
                term.selection = None;
            }
            ui.close();
        }
        if ui.add_enabled(running, egui::Button::new("Paste")).clicked() {
            want_paste = true;
            ui.close();
        }
        if ui.add_enabled(running, egui::Button::new("Clear")).clicked() {
            want_clear = true;
            ui.close();
        }
        if !term.demo && ui.button("Restart").clicked() {
            want_restart = true;
            ui.close();
        }
    });
    if want_clear {
        term.send("\x0c");
    }
    if want_restart {
        let ctx = ui.ctx().clone();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || ctx.request_repaint());
        term.restart(wake);
        toast = Some("Shell restarted".to_owned());
    }
    if want_paste {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
    }

    // Direct desktop keyboard input into the PTY whenever focused.
    if focused {
        let mut to_send = Vec::new();
        let mut scroll_delta: isize = 0;
        let mut copy_now = false;
        // Bash-like shells at their prompt (full-screen programs read the modifiers).
        let readline = term.editor.is_none()
            && term.shell != Shell::Cmd
            && (term.shell != Shell::Default || !cfg!(windows))
            && !term.parser.screen().alternate_screen();
        ui.input(|i| {
            for ev in &i.events {
                match ev {
                    egui::Event::Paste(text) if !text.is_empty() => {
                        let normalized = text.replace("\r\n", "\r").replace('\n', "\r");
                        to_send.push(normalized);
                    }
                    egui::Event::Text(text) if !text.is_empty() => {
                        to_send.push(text.clone());
                    }
                    // egui turns Ctrl+C / Ctrl+X into these, with no key event: without a
                    // selection they are the shell's interrupt and ^X.
                    egui::Event::Copy => {
                        if has_sel {
                            copy_now = true;
                        } else if i.modifiers.ctrl && !i.modifiers.shift {
                            to_send.push("\x03".to_owned());
                        }
                    }
                    egui::Event::Cut => to_send.push("\x18".to_owned()),
                    egui::Event::Key { key, pressed: true, modifiers, .. } => {
                        if modifiers.ctrl && modifiers.shift && *key == Key::C {
                            copy_now = true;
                            continue;
                        }
                        if modifiers.ctrl && !modifiers.shift && *key == Key::C && has_sel {
                            copy_now = true;
                            continue;
                        }
                        if modifiers.shift && !modifiers.ctrl && !modifiers.alt {
                            match key {
                                Key::PageUp => {
                                    scroll_delta += term.rows.saturating_sub(1).max(1) as isize;
                                    continue;
                                }
                                Key::PageDown => {
                                    scroll_delta -= term.rows.saturating_sub(1).max(1) as isize;
                                    continue;
                                }
                                _ => {}
                            }
                        }
                        if modifiers.ctrl
                            && !modifiers.alt
                            && let Some(byte) = ctrl_key_byte(*key)
                        {
                            to_send.push(String::from(byte as char));
                            continue;
                        }
                        let mut mods = *modifiers;
                        if readline && is_arrow(*key) {
                            mods.shift = false;
                            // Only Left/Right have word moves; Up/Down stay history.
                            if matches!(key, Key::ArrowUp | Key::ArrowDown) {
                                mods = Modifiers::NONE;
                            }
                        }
                        if let Some(seq) = special_key_seq(*key, mods) {
                            to_send.push(seq);
                        }
                    }
                    _ => {}
                }
            }
        });
        if copy_now && let Some(text) = term.selected_text() {
            ui.ctx().copy_text(text);
            term.selection = None;
        }
        if scroll_delta != 0 {
            term.adjust_scrollback(scroll_delta);
        }
        if running {
            for chunk in to_send {
                term.send(&chunk);
            }
        }
    }

    // Paint Orbit's prompt effects and the VT100 grid, clipped to the notched interior bands.
    let layer_id = ui.painter().layer_id();
    let start_idx = ui.ctx().graphics(|g| g.get(layer_id).map_or(0, |l| l.next_idx().0));
    let painter = ui.painter().clone();
    let clip = painter.with_clip_rect(notched.inner.intersect(ui.clip_rect()));
    let screen = term.parser.screen();
    let (s_rows, s_cols) = screen.size();
    let (cur_r, cur_c) = screen.cursor_position();
    let sel = term.selection.map(|(a, b)| if a <= b { (a, b) } else { (b, a) });
    let shell_prompt = !screen.alternate_screen();
    let cmd_running = term.command_running();
    let active_rows = (term.has_output && shell_prompt).then(|| active_prompt_line(screen, true)).flatten();
    let mut prompt_bands: Vec<(u16, u16)> = Vec::new();
    if term.has_output && shell_prompt {
        for rows in past_prompt_lines(screen) {
            if Some(rows) != active_rows {
                prompt_bands.push(rows);
            }
        }
        if let Some(rows) = active_rows {
            prompt_bands.push(rows);
        }
    }

    if use_wrapped && !wrap::is_tui(screen) {
        let wrapped = wrap::layout_wrapped(screen, &wrap_slots, &prompt_bands, active_rows);
        if term.has_output && shell_prompt {
            for (rect, is_active, cursor_x) in wrapped.prompt_segments(surface, cell_w, cell_h) {
                if is_active {
                    paint_selected_line_busy(&clip, rect, t.fx.agent, fx_now, cursor_x, cmd_running);
                    fx_now.animate(ui.ctx());
                } else {
                    paint_inactive_line(&clip, rect, t.fx.agent);
                }
            }
        }
        for vr in &wrapped.rows {
            let pad_x = if shell_prompt && vr.is_prompt { PROMPT_PAD_X } else { 0.0 };
            paint_cells(
                ui,
                &clip,
                screen,
                vr.cells.iter().copied(),
                pos2(vr.slot.left + pad_x, vr.slot.y),
                (cell_w, cell_h),
                (&font, &bold),
                t,
                sel,
                shell_prompt,
            );
        }
        if focused
            && !screen.hide_cursor()
            && screen.scrollback() == 0
            && let Some((vrow, vcol)) = wrapped.cursor
            && let Some(vr) = wrapped.rows.get(vrow)
        {
            let blink_on = !fx_now.full() || (fx_now.time % 1.2) < 0.6;
            if fx_now.full() {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            }
            let pad_x = if shell_prompt && vr.is_prompt { PROMPT_PAD_X } else { 0.0 };
            let x = vr.slot.left + pad_x + f32::from(vcol) * cell_w;
            if blink_on {
                clip.rect_filled(Rect::from_min_size(pos2(x, vr.slot.y), vec2(1.5, cell_h)), 0.0, t.work.terminal_ansi[0]);
            }
        }
    } else {
        if term.has_output && shell_prompt {
            for &rows in &prompt_bands {
                if Some(rows) != active_rows {
                    let rect = prompt_band_rect(host, surface, rows, cell_h);
                    paint_inactive_line(&clip, rect, t.fx.agent);
                }
            }
            if let Some(rows) = active_rows {
                let prompt_rect = prompt_band_rect(host, surface, rows, cell_h);
                let cursor_x = host.left() + PROMPT_PAD_X + (f32::from(cur_c) + 0.5) * cell_w;
                paint_selected_line_busy(&clip, prompt_rect, t.fx.agent, fx_now, Some(cursor_x), cmd_running);
                fx_now.animate(ui.ctx());
            }
        }
        let row_pad_x = |r: u16| -> f32 {
            if shell_prompt && prompt_bands.iter().any(|&(s, e)| r >= s && r <= e) {
                PROMPT_PAD_X
            } else {
                0.0
            }
        };

        for r in 0..s_rows {
            let y = host.top() + f32::from(r) * cell_h;
            if y + cell_h > notched.inner.bottom() {
                break;
            }
            paint_cells(
                ui,
                &clip,
                screen,
                (0..s_cols).map(|c| (c, r, c)),
                pos2(host.left() + row_pad_x(r), y),
                (cell_w, cell_h),
                (&font, &bold),
                t,
                sel,
                shell_prompt,
            );
        }

        // Blinking 1 px bar cursor when focused and at scrollback 0 (same as Orbit mobile).
        if focused && !screen.hide_cursor() && screen.scrollback() == 0 {
            let blink_on = !fx_now.full() || (fx_now.time % 1.2) < 0.6;
            if fx_now.full() {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            }
            let x = host.left() + row_pad_x(cur_r) + f32::from(cur_c) * cell_w;
            let y = host.top() + f32::from(cur_r) * cell_h;
            if blink_on {
                clip.rect_filled(Rect::from_min_size(pos2(x, y), vec2(1.5, cell_h)), 0.0, t.work.terminal_ansi[0]);
            }
        }
    }

    // Scrollback badge ("↑ N lines"): click to jump back to the bottom (clear of any top-right notch).
    if screen.scrollback() > 0 {
        let text = format!("↑ {} lines", screen.scrollback());
        let g = ui.fonts_mut(|f| f.layout_no_wrap(text, CONTROL.font_id(), t.on_fill));
        let right_top = notched
            .bands
            .iter()
            .filter(|b| (b.right() - notched.inner.right()).abs() < 1.5)
            .map(|b| b.top())
            .fold(f32::INFINITY, f32::min);
        let badge_top = if right_top.is_finite() { right_top } else { notched.inner.top() } + 8.0;
        let br = Rect::from_min_size(
            pos2(notched.inner.right() - g.size().x - 20.0 - 8.0, badge_top),
            vec2(g.size().x + 20.0, 22.0),
        );
        gradient_rect(&clip, br, 11.0, &t.fill_grad());
        clip.galley(br.center() - g.size() / 2.0, g, t.on_fill);
        let tap = ui.interact(br.expand2(vec2(6.0, 6.0)), window_id.with("to-bottom"), Sense::click());
        tap.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Jump to bottom"));
        if tap.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if tap.clicked() {
            term.scroll_pixels = 0.0;
            term.parser.screen_mut().set_scrollback(0);
        }
    }

    // Empty hint before the first output arrives.
    if !term.has_output {
        let hint = match &term.status {
            TerminalStatus::Error(err) => format!("Terminal error: {err}"),
            _ => "Starting shell…".to_owned(),
        };
        empty_hint(ui, notched.inner, &hint, t.muted);
    }

    // Session exited / failed notice strip at the bottom of the window.
    let notice = match &term.status {
        TerminalStatus::Exited(code) => Some(format!("Session ended (exit {}). Press Restart to start a new shell.", code.unwrap_or(0))),
        TerminalStatus::Error(err) if term.has_output => Some(format!("Terminal error: {err}")),
        _ => None,
    };
    if let Some(text) = notice {
        let strip = Rect::from_min_max(
            pos2(notched.inner.left(), notched.inner.bottom() - 38.0),
            notched.inner.max,
        );
        clip.rect_filled(strip, CornerRadius { nw: 0, ne: 0, sw: 7, se: 7 }, fade(t.work.background, 0.92));
        clip.rect_filled(Rect::from_min_size(strip.min, vec2(strip.width(), 1.0)), 0.0, t.border);
        let avail = strip.shrink2(vec2(10.0, 6.0));
        let g = ui.fonts_mut(|f| {
            let mut job = LayoutJob::single_section(
                text,
                TextFormat { font_id: CODE_LINE.font_id(), color: t.muted, ..Default::default() },
            );
            job.wrap = TextWrapping::truncate_at_width(avail.width());
            f.layout_job(job)
        });
        clip.galley(pos2(avail.left(), avail.center().y - g.size().y / 2.0), g, t.muted);
    }

    if notched.is_notched() || notched.bands.len() > 1 {
        fx::clip_shapes_to_bands(ui.ctx(), layer_id, start_idx, &notched.bands);
    }

    toast
}

/// A centred mono hint inside an empty `.tui-window`.
pub(crate) fn empty_hint(ui: &Ui, rect: Rect, text: &str, color: Color32) {
    let style = CODE.line_height(1.6);
    let mut job = style.job(text, color, (rect.width() - 48.0).max(40.0));
    job.halign = Align::Center;
    let g = ui.fonts_mut(|f| f.layout_job(job));
    let pos = pos2(rect.center().x, rect.center().y - g.size().y / 2.0);
    ui.painter().with_clip_rect(rect).galley(pos, g, color);
}

#[derive(Clone, Copy, PartialEq)]
struct CellStyle {
    fg: Color32,
    bg: Color32,
    bold: bool,
    italic: bool,
    underline: bool,
}

#[allow(clippy::too_many_arguments)]
fn paint_cells(
    ui: &Ui,
    painter: &egui::Painter,
    screen: &vt100::Screen,
    cells: impl IntoIterator<Item = (u16, u16, u16)>,
    origin: Pos2,
    cell: (f32, f32),
    fonts: (&FontId, &FontId),
    t: &Tokens,
    sel: Option<((u16, u16), (u16, u16))>,
    shell_prompt: bool,
) {
    let (cell_w, cell_h) = cell;
    let default_bg = t.work.background;
    let default_fg = t.work.terminal_text;
    let sel_bg = fade(t.work.terminal_ansi[1], 0.32);

    let mut run = String::new();
    let mut run_start = 0u16;
    let mut run_next = 0u16;
    let mut run_style: Option<CellStyle> = None;

    let flush = |run: &mut String, start: u16, style: Option<CellStyle>| {
        let Some(st) = style else { return };
        if run.is_empty() {
            return;
        }
        let x = origin.x + f32::from(start) * cell_w;
        let n = run.chars().count() as f32;
        if st.bg != Color32::TRANSPARENT {
            painter.rect_filled(Rect::from_min_size(pos2(x, origin.y), vec2(n * cell_w, cell_h)), 0.0, st.bg);
        }
        if run.trim().is_empty() {
            run.clear();
            return;
        }
        let fmt = TextFormat {
            font_id: if st.bold { fonts.1.clone() } else { fonts.0.clone() },
            color: st.fg,
            italics: st.italic,
            underline: if st.underline { Stroke::new(1.0, st.fg) } else { Stroke::NONE },
            ..Default::default()
        };
        let g = ui.fonts_mut(|f| f.layout_job(LayoutJob::single_section(std::mem::take(run), fmt)));
        painter.galley(pos2(x, origin.y + (cell_h - g.size().y) / 2.0), g, st.fg);
    };

    for (vcol, row, c) in cells {
        let Some(cell_ref) = screen.cell(row, c) else { continue };
        if cell_ref.is_wide_continuation() {
            continue;
        }
        let mut fg_c = cell_ref.fgcolor();
        // Bold + ANSI 0..7 -> bright 8..15 (matches Orbit mobile / xterm).
        if cell_ref.bold()
            && let vt100::Color::Idx(i) = fg_c
            && i < 8
        {
            fg_c = vt100::Color::Idx(i + 8);
        }
        let mut fg = if shell_prompt {
            match fg_c {
                PROMPT_BODY => default_fg,
                PROMPT_CONTEXT => lerp(default_fg, default_bg, 0.22),
                PROMPT_CHEVRON => lerp(t.fx.agent[0], default_fg, 0.28),
                _ => ansi_color(fg_c, default_fg, t),
            }
        } else {
            ansi_color(fg_c, default_fg, t)
        };
        let mut bg = ansi_color(cell_ref.bgcolor(), Color32::TRANSPARENT, t);
        if cell_ref.inverse() {
            let real_bg = if bg == Color32::TRANSPARENT { default_bg } else { bg };
            (fg, bg) = (real_bg, fg);
        }
        if let Some((start, end)) = sel
            && start != end
            && (row, c) >= start
            && (row, c) <= end
        {
            bg = sel_bg;
        }
        let style = CellStyle {
            fg,
            bg,
            bold: cell_ref.bold(),
            italic: cell_ref.italic(),
            underline: cell_ref.underline(),
        };
        let contents = cell_ref.contents();
        if is_prompt_separator(shell_prompt, fg_c, contents) {
            flush(&mut run, run_start, run_style);
            run_style = None;
            let cell_rect = Rect::from_min_size(pos2(origin.x + f32::from(vcol) * cell_w, origin.y), vec2(cell_w, cell_h));
            if style.bg != Color32::TRANSPARENT {
                painter.rect_filled(cell_rect, 0.0, style.bg);
            }
            paint_prompt_separator(painter, cell_rect, style.fg, lerp(t.fx.agent[0], default_fg, 0.15));
            run_start = vcol + 1;
            run_next = run_start;
            continue;
        }
        let ascii = contents.is_empty() || contents.is_ascii();
        if run_style != Some(style) || !ascii || vcol != run_next {
            flush(&mut run, run_start, run_style);
            run_start = vcol;
            run_style = Some(style);
        }
        if contents.is_empty() {
            run.push(' ');
        } else {
            run.push_str(contents);
        }
        run_next = vcol + if cell_ref.is_wide() { 2 } else { 1 };
        if !ascii {
            flush(&mut run, run_start, run_style);
            run_start = run_next;
        }
    }
    flush(&mut run, run_start, run_style);
}

fn ansi_color(c: vt100::Color, fallback: Color32, t: &Tokens) -> Color32 {
    match c {
        vt100::Color::Default => fallback,
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
        vt100::Color::Idx(idx) => xterm_256(idx, t),
    }
}

fn hex_color(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Theme/agent-synced ANSI 0–15 palette (from Orbit mobile) + standard xterm 256-color palette.
fn xterm_256(idx: u8, t: &Tokens) -> Color32 {
    const DARK: [u32; 16] = [
        0x16192c, 0xef7b6b, 0x5ad08a, 0xf0b54a, 0, 0, 0, 0xbcc4e4,
        0x5a6282, 0xf6a98f, 0x6ee7b7, 0xf8c684, 0, 0, 0, 0xffffff,
    ];
    const LIGHT: [u32; 16] = [
        0x161a33, 0xbd382b, 0x1c7a45, 0x8f6000, 0, 0, 0, 0xd9e0f5,
        0x5a6185, 0xef7b6b, 0x5ad08a, 0xf0b54a, 0, 0, 0, 0xffffff,
    ];
    match idx {
        4 | 12 => return t.work.terminal_ansi[0],
        5 | 13 => return t.work.terminal_ansi[1],
        6 | 14 => return t.work.terminal_ansi[2],
        _ => {}
    }
    if idx < 16 {
        let colors = if t.fx.fx.light { LIGHT } else { DARK };
        return hex_color(colors[usize::from(idx)]);
    }
    if idx < 232 {
        let n = idx - 16;
        let to_c = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
        return Color32::from_rgb(to_c(n / 36), to_c((n / 6) % 6), to_c(n % 6));
    }
    let gray = 8 + (idx - 232) * 10;
    Color32::from_rgb(gray, gray, gray)
}

fn is_arrow(key: Key) -> bool {
    matches!(key, Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight)
}

/// The bytes of an editing or navigation key, xterm's way: modified arrows, Home, End and
/// Delete carry the modifiers (word jumps, shell selection).
fn special_key_seq(key: Key, mods: Modifiers) -> Option<String> {
    let code = 1 + u8::from(mods.shift) + 2 * u8::from(mods.alt) + 4 * u8::from(mods.ctrl);
    let cursor = match key {
        Key::ArrowUp => Some('A'),
        Key::ArrowDown => Some('B'),
        Key::ArrowRight => Some('C'),
        Key::ArrowLeft => Some('D'),
        Key::Home => Some('H'),
        Key::End => Some('F'),
        _ => None,
    };
    if let Some(c) = cursor {
        return Some(if code == 1 { format!("\x1b[{c}") } else { format!("\x1b[1;{code}{c}") });
    }
    let tilde = match key {
        Key::Delete => Some(3),
        Key::PageUp => Some(5),
        Key::PageDown => Some(6),
        _ => None,
    };
    if let Some(n) = tilde {
        return Some(if code == 1 { format!("\x1b[{n}~") } else { format!("\x1b[{n};{code}~") });
    }
    let seq = match key {
        // Delete the word before the cursor.
        Key::Backspace if mods.ctrl => "\x17",
        Key::Backspace if mods.alt => "\x1b\x7f",
        Key::Backspace => "\x7f",
        Key::Tab if mods.shift => "\x1b[Z",
        _ if mods.ctrl || mods.alt => return None,
        // The function keys, as xterm sends them: the app takes none of them from a shell.
        Key::F1 => "\x1bOP",
        Key::F2 => "\x1bOQ",
        Key::F3 => "\x1bOR",
        Key::F4 => "\x1bOS",
        Key::F5 => "\x1b[15~",
        Key::F6 => "\x1b[17~",
        Key::F7 => "\x1b[18~",
        Key::F8 => "\x1b[19~",
        Key::F9 => "\x1b[20~",
        Key::F10 => "\x1b[21~",
        Key::F11 => "\x1b[23~",
        Key::F12 => "\x1b[24~",
        Key::Enter => "\r",
        Key::Tab => "\t",
        Key::Escape => "\x1b",
        _ => return None,
    };
    Some(seq.to_owned())
}

fn ctrl_key_byte(key: Key) -> Option<u8> {
    Some(match key {
        Key::A => 1,
        Key::B => 2,
        Key::C => 3,
        Key::D => 4,
        Key::E => 5,
        Key::F => 6,
        Key::G => 7,
        Key::H => 8,
        Key::J => 10,
        Key::K => 11,
        Key::L => 12,
        Key::M => 13,
        Key::N => 14,
        Key::O => 15,
        Key::P => 16,
        Key::Q => 17,
        Key::R => 18,
        Key::S => 19,
        Key::U => 21,
        Key::W => 23,
        Key::X => 24,
        Key::Y => 25,
        Key::Z => 26,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_keys_send_xterm_sequences() {
        let seq = |k, m| special_key_seq(k, m).unwrap();
        assert_eq!(seq(Key::ArrowLeft, Modifiers::NONE), "\x1b[D");
        assert_eq!(seq(Key::ArrowLeft, Modifiers::CTRL), "\x1b[1;5D");
        assert_eq!(seq(Key::End, Modifiers::SHIFT), "\x1b[1;2F");
        assert_eq!(seq(Key::Delete, Modifiers::CTRL), "\x1b[3;5~");
        assert_eq!(seq(Key::Backspace, Modifiers::CTRL), "\x17");
    }
}
