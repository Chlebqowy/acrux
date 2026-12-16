//! Terminal tab UI, ported from Orbit mobile (`agy-pocket/android-egui/src/terminal.rs`)
//! without custom shell rice and with direct desktop keyboard input (no mobile composer bar).

use super::super::tip::Tip;
use super::input;
use std::sync::Arc;

use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align, Color32, CornerRadius, FontId, Id, Layout, Pos2, Rect, Sense,
    Stroke, TextFormat, Ui, UiBuilder, pos2, vec2,
};

use super::prompt::{
    PROMPT_BODY, PROMPT_CHEVRON, PROMPT_CONTEXT, active_prompt_line, is_prompt_separator,
    paint_prompt_separator, past_prompt_lines, prompt_band_rect,
};
use super::wrap;
use super::{FONT_SIZE, LINE_HEIGHT, TerminalState, TerminalStatus};
use crate::ui::fonts::{self, Weight};
use crate::ui::fx::selected_line::{paint_inactive_line, paint_selected_line_busy};
use crate::ui::fx::{self, Fx};
use crate::ui::icons::Icon;
use crate::orbit::backend::BackendKind;
use crate::ui::paint::{fade, gradient_rect, lerp};
use crate::ui::style::Tokens;
use crate::ui::tui_key::{KEY_H, KeyLook, TuiKey};
use crate::ui::typography::{CODE, CODE_LINE, CONTROL};

/// Gap between the `.tui-toolbar` and the `.tui-window` (shared with the app tab).
pub(crate) const GAP: f32 = 8.0;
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
    agent: BackendKind,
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
            if let Some(link) = &term.remote {
                TuiKey::new(&link.name, KeyLook::Agent).static_label().show(ui, t).tip(format!("Shell on {}", link.url()));
            }
            let kind = TuiKey::new(&shell_label, KeyLook::Agent).icon(Icon::Terminal, 13.0);
            if term.editor.is_some() || term.remote.is_some() {
                kind.static_label().show(ui, t).tip(term.cwd());
            } else {
                let tip = format!("{}\nNext shell or agent TUI (Alt+Shift+J)", term.cwd());
                if kind.show(ui, t).tip(&tip).clicked() {
                    let ctx = ui.ctx().clone();
                    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || ctx.request_repaint());
                    term.cycle(agent, wake);
                }
            }
            if TuiKey::new("A−", KeyLook::Tone(t.info))
                .show(ui, t)
                .tip("Zoom out terminal text (Alt+Shift+-)")
                .clicked()
            {
                term.zoom_by(-1.0);
                term.focus_requested = true;
            }
            if (term.font_size - FONT_SIZE).abs() > 0.25 {
                let pct = format!("{}%", ((term.font_size / FONT_SIZE) * 100.0).round() as i32);
                if TuiKey::new(&pct, KeyLook::Agent)
                    .show(ui, t)
                    .tip("Reset terminal zoom to 100% (Alt+Shift+0)")
                    .clicked()
                {
                    term.reset_zoom();
                    term.focus_requested = true;
                }
            }
            if TuiKey::new("A+", KeyLook::Tone(t.info))
                .show(ui, t)
                .tip("Zoom in terminal text (Alt+Shift+=)")
                .clicked()
            {
                term.zoom_by(1.0);
                term.focus_requested = true;
            }
        },
        |ui| restart_key.show(ui, t).tip("Restart the shell").clicked(),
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
pub(crate) fn show_window(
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
            (host.width() / cell_w).floor().max(1.0) as u16,
            (host.height() / cell_h).floor().max(1.0) as u16,
        )
    };
    term.update_size(cols, rows);

    input::pointer(ui, &resp, term, host, (cell_w, cell_h), &wrap_slots, copy_on_select);
    let toast = input::menu(ui, &resp, term, running);
    if focused {
        input::keyboard(ui, term, running);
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
            paint_cells(
                ui,
                &clip,
                screen,
                vr.cells.iter().copied(),
                pos2(vr.slot.left, vr.slot.y),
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
            if fx_now.full() && ui.ctx().input(|i| i.viewport().minimized != Some(true)) {
                let until_toggle = (0.6 - (fx_now.time % 0.6)).max(0.016);
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(until_toggle));
            }
            let x = vr.slot.left + f32::from(vcol) * cell_w;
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
                let cursor_x = host.left() + (f32::from(cur_c) + 0.5) * cell_w;
                paint_selected_line_busy(&clip, prompt_rect, t.fx.agent, fx_now, Some(cursor_x), cmd_running);
                fx_now.animate(ui.ctx());
            }
        }
        let max_vis_rows = (((notched.inner.bottom() - host.top()) / cell_h).floor().max(0.0) as u16).min(s_rows);
        let grid_key = {
            use std::hash::{DefaultHasher, Hash, Hasher};
            let mut h = DefaultHasher::new();
            (
                term.content_rev,
                screen.scrollback(),
                max_vis_rows,
                s_cols,
                sel,
                term.font_size.to_bits(),
                shell_prompt,
                t.dark,
            )
                .hash(&mut h);
            (
                t.work.background,
                t.work.terminal_text,
                t.work.terminal_ansi,
                t.fx.agent[0],
                ui.ctx().pixels_per_point().to_bits(),
                fonts::generation(),
            )
                .hash(&mut h);
            h.finish()
        };
        let grid_cache_id = window_id.with("term-grid-cache");
        let cached_rows: Arc<Vec<Vec<CachedCellItem>>> = if let Some((k, rows)) =
            ui.ctx().data(|d| d.get_temp::<(u64, Arc<Vec<Vec<CachedCellItem>>>)>(grid_cache_id))
            && k == grid_key
        {
            rows
        } else {
            let mut built = Vec::with_capacity(usize::from(max_vis_rows));
            for r in 0..max_vis_rows {
                built.push(build_cell_row(
                    ui,
                    screen,
                    (0..s_cols).map(|c| (c, r, c)),
                    (&font, &bold),
                    t,
                    sel,
                    shell_prompt,
                ));
            }
            let arc = Arc::new(built);
            ui.ctx().data_mut(|d| d.insert_temp(grid_cache_id, (grid_key, arc.clone())));
            arc
        };
        for (r, row_items) in cached_rows.iter().enumerate() {
            let y = host.top() + (r as f32) * cell_h;
            paint_cached_row(&clip, row_items, pos2(host.left(), y), (cell_w, cell_h));
        }

        // Blinking 1 px bar cursor when focused and at scrollback 0 (same as Orbit mobile).
        if focused && !screen.hide_cursor() && screen.scrollback() == 0 {
            let blink_on = !fx_now.full() || (fx_now.time % 1.2) < 0.6;
            if fx_now.full() && ui.ctx().input(|i| i.viewport().minimized != Some(true)) {
                let until_toggle = (0.6 - (fx_now.time % 0.6)).max(0.016);
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(until_toggle));
            }
            let x = host.left() + f32::from(cur_c) * cell_w;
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
        gradient_rect(&clip, br, t.surface.pill_radius(br.height()), &t.fill_grad());
        clip.galley(br.center() - g.size() / 2.0, g, t.on_fill);
        let tap = ui.interact(br.expand2(vec2(6.0, 6.0)), window_id.with("to-bottom"), Sense::click());
        tap.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Jump to bottom"));
        if tap.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if tap.clicked() {
            term.scroll_pixels = 0.0;
            term.parser.screen_mut().set_scrollback(0);
            term.content_rev = super::next_rev();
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

enum CachedCellItem {
    Bg { col: u16, cols: u16, color: Color32 },
    Text { col: u16, fg: Color32, galley: Arc<egui::Galley> },
    PromptSep { col: u16, fg: Color32, bg: Color32, accent: Color32 },
}

fn paint_cached_row(
    painter: &egui::Painter,
    items: &[CachedCellItem],
    origin: Pos2,
    (cell_w, cell_h): (f32, f32),
) {
    for item in items {
        match item {
            CachedCellItem::Bg { col, cols, color } => {
                let x = origin.x + f32::from(*col) * cell_w;
                painter.rect_filled(Rect::from_min_size(pos2(x, origin.y), vec2(f32::from(*cols) * cell_w, cell_h)), 0.0, *color);
            }
            CachedCellItem::Text { col, fg, galley } => {
                let x = origin.x + f32::from(*col) * cell_w;
                painter.galley(pos2(x, origin.y + (cell_h - galley.size().y) / 2.0), galley.clone(), *fg);
            }
            CachedCellItem::PromptSep { col, fg, bg, accent } => {
                let cell_rect = Rect::from_min_size(pos2(origin.x + f32::from(*col) * cell_w, origin.y), vec2(cell_w, cell_h));
                if *bg != Color32::TRANSPARENT {
                    painter.rect_filled(cell_rect, 0.0, *bg);
                }
                paint_prompt_separator(painter, cell_rect, *fg, *accent);
            }
        }
    }
}

fn build_cell_row(
    ui: &Ui,
    screen: &vt100::Screen,
    cells: impl IntoIterator<Item = (u16, u16, u16)>,
    fonts: (&FontId, &FontId),
    t: &Tokens,
    sel: Option<((u16, u16), (u16, u16))>,
    shell_prompt: bool,
) -> Vec<CachedCellItem> {
    let default_bg = t.work.background;
    let default_fg = t.work.terminal_text;
    let sel_bg = fade(t.work.terminal_ansi[1], 0.32);

    let mut out = Vec::new();
    let mut run = String::new();
    let mut run_start = 0u16;
    let mut run_next = 0u16;
    let mut run_style: Option<CellStyle> = None;

    let flush = |out: &mut Vec<CachedCellItem>, run: &mut String, start: u16, next: u16, style: Option<CellStyle>| {
        let Some(st) = style else { return };
        if run.is_empty() {
            return;
        }
        let cols = next.saturating_sub(start).max(run.chars().count() as u16);
        if st.bg != Color32::TRANSPARENT {
            out.push(CachedCellItem::Bg { col: start, cols, color: st.bg });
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
        let galley = ui.fonts_mut(|f| f.layout_job(LayoutJob::single_section(std::mem::take(run), fmt)));
        out.push(CachedCellItem::Text { col: start, fg: st.fg, galley });
    };

    for (vcol, row, c) in cells {
        let Some(cell_ref) = screen.cell(row, c) else { continue };
        if cell_ref.is_wide_continuation() {
            continue;
        }
        let mut fg_c = cell_ref.fgcolor();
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
            flush(&mut out, &mut run, run_start, run_next, run_style);
            run_style = None;
            out.push(CachedCellItem::PromptSep {
                col: vcol,
                fg: style.fg,
                bg: style.bg,
                accent: lerp(t.fx.agent[0], default_fg, 0.15),
            });
            run_start = vcol + 1;
            run_next = run_start;
            continue;
        }
        let ascii = contents.is_empty() || contents.is_ascii();
        if run_style != Some(style) || !ascii || vcol != run_next {
            flush(&mut out, &mut run, run_start, run_next, run_style);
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
            flush(&mut out, &mut run, run_start, run_next, run_style);
            run_start = run_next;
        }
    }
    flush(&mut out, &mut run, run_start, run_next, run_style);
    out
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
    let items = build_cell_row(ui, screen, cells, fonts, t, sel, shell_prompt);
    paint_cached_row(painter, &items, origin, cell);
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
pub(crate) fn xterm_256(idx: u8, t: &Tokens) -> Color32 {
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
