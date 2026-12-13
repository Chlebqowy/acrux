//! Painted controls shared by Acrux's panels, copied from Orbit's egui drawer
//! (`agy-pocket/android-egui/src/drawer.rs`, "Controls") and adapted to Acrux's [`Tokens`] and to
//! the desktop: every control has a hover state, a tooltip and a visible keyboard focus.
//!
//! Each takes the rect it fills: panels lay themselves out with explicit rects like Orbit does.

use std::sync::Arc;

use super::tip::Tip;
use super::fonts::{Family, TextStyle, Weight};
use super::typography::{CODE_LINE, CONTROL, LABEL, META, TAG, TEXT_BOLD};
use egui::{Color32, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::fx::{self, Ease, Env, Floating, Fx};
use super::icons::{Icon, paint_icon};
use super::paint::{Gradient, galley, gradient_rect, one_line, text_left};
use super::style::Tokens;

/// Opacity of disabled controls.
pub const DISABLED: f32 = 0.42;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Btn {
    /// Agent-tinted sweep with a border; hover brighter.
    Secondary,
    /// Transparent; hover raised.
    Ghost,
    /// The ramp fill with `on_fill` text (one per view).
    Primary,
    /// Removes something: danger tint, border and text.
    Danger,
}

/// A click target with its accessibility label (`selected` for radio-like buttons).
pub fn interact(
    ui: &Ui,
    rect: Rect,
    salt: impl egui::AsIdSalt,
    label: &str,
    enabled: bool,
    selected: Option<bool>,
) -> Response {
    let id = ui.scope_id().with(("acrux-ctrl", salt));
    let r = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    let label = label.to_owned();
    r.widget_info(move || match selected {
        Some(s) => egui::WidgetInfo::selected(egui::Role::Button, enabled, s, &label),
        None => egui::WidgetInfo::labeled(egui::Role::Button, enabled, &label),
    });
    r
}

/// Keyboard focus ring around `rect` (drawn when the control or row is the keyboard target).
pub fn focus_ring(ui: &Ui, rect: Rect, radius: f32, t: &Tokens) {
    ui.painter().rect_stroke(rect.expand(1.5), crate::ui::fx::grow_radius(radius, 1.5), Stroke::new(1.5, t.accent_strong), StrokeKind::Outside);
}

/// A ghost icon button: hover raised, `text2` until hovered.
pub fn icon_button(ui: &Ui, rect: Rect, label: &str, icon: Icon, size: f32, enabled: bool, t: &Tokens) -> Response {
    let r = interact(ui, rect, label, label, enabled, None);
    let o = if enabled { 1.0 } else { DISABLED };
    let fg = if r.hovered() && enabled {
        ui.painter().rect_filled(rect, t.surface.ctrl_radius, t.hover);
        t.text
    } else {
        t.text2
    };
    paint_icon(ui.painter(), icon, rect.center(), size, fg.gamma_multiply(o));
    r.tip(label)
}

/// Width of Orbit mobile's `.btn-xs` (padding 0 12, gap 4, 12px, +2px border).
pub fn xs_width(ui: &Ui, icon: Option<f32>, label: &str, kind: Btn) -> f32 {
    let g = xs_style(kind).galley(ui, label, Color32::WHITE);
    12.0 + icon.map_or(0.0, |s| s + 4.0) + g.size().x + 12.0 + 2.0
}

/// Orbit mobile's `.btn-xs` (28 high, radius pill, 12px, gap 4).
pub fn xs_button(
    ui: &Ui,
    rect: Rect,
    kind: Btn,
    icon: Option<(Icon, f32)>,
    label: &str,
    enabled: bool,
    t: &Tokens,
) -> Response {
    let r = interact(ui, rect, label, label, enabled, None);
    paint_button_styled(ui, &r, rect, kind, t.surface.pill_radius(rect.height()), icon, label, xs_style(kind), 4.0, enabled, t);
    r
}

/// Orbit mobile's `.btn-sm` (36 high, radius 8, 12px 600, gap 8).
pub fn sm_button(
    ui: &Ui,
    rect: Rect,
    kind: Btn,
    icon: Option<(Icon, f32)>,
    label: &str,
    enabled: bool,
    t: &Tokens,
) -> Response {
    let r = interact(ui, rect, label, label, enabled, None);
    paint_button_styled(ui, &r, rect, kind, t.surface.ctrl_radius, icon, label, CONTROL, 8.0, enabled, t);
    r
}

fn xs_style(kind: Btn) -> TextStyle {
    TextStyle::new(Family::Sans, if kind == Btn::Ghost { Weight::W500 } else { Weight::W600 }, 12.0)
}

/// A labelled button of `kind` with an optional icon, content centred; pressed shrinks to 96 %.
#[allow(clippy::too_many_arguments)]
pub fn button(
    ui: &Ui,
    rect: Rect,
    kind: Btn,
    radius: f32,
    icon: Option<(Icon, f32)>,
    label: &str,
    enabled: bool,
    t: &Tokens,
) -> Response {
    let r = interact(ui, rect, label, label, enabled, None);
    paint_button(ui, &r, rect, kind, radius, icon, label, enabled, t);
    r
}

/// The look of a [`button`] over a response the caller made (flowing layouts allocate theirs).
#[allow(clippy::too_many_arguments)]
pub fn paint_button(
    ui: &Ui,
    r: &Response,
    rect: Rect,
    kind: Btn,
    radius: f32,
    icon: Option<(Icon, f32)>,
    label: &str,
    enabled: bool,
    t: &Tokens,
) {
    paint_button_styled(ui, r, rect, kind, radius, icon, label, CONTROL, 6.0, enabled, t);
}

#[allow(clippy::too_many_arguments)]
fn paint_button_styled(
    ui: &Ui,
    r: &Response,
    rect: Rect,
    kind: Btn,
    radius: f32,
    icon: Option<(Icon, f32)>,
    label: &str,
    style: TextStyle,
    gap: f32,
    enabled: bool,
    t: &Tokens,
) {
    let o = if enabled { 1.0 } else { DISABLED };
    let hovered = r.hovered() && enabled;
    let pressed = r.is_pointer_button_down_on() && enabled && kind != Btn::Ghost;
    let s = fx::tween(ui.ctx(), r.id.with("press"), if pressed { 0.96 } else { 1.0 }, 0.18, Ease::STANDARD);
    let rect = Rect::from_center_size(rect.center(), rect.size() * s);
    let p = ui.painter();
    let fg = match kind {
        Btn::Secondary => {
            secondary_fill(p, rect, radius, hovered, o, t);
            t.text
        }
        Btn::Ghost => {
            if hovered {
                p.rect_filled(rect, radius, t.fx.surface_raised);
                t.text
            } else {
                t.text2
            }
        }
        Btn::Primary => {
            let g = if hovered { Gradient::even(120.0, &[t.fill[1], t.fill[0]]) } else { t.fill_grad() };
            gradient_rect(p, rect, radius, &g.gamma_multiply(o));
            t.on_fill
        }
        Btn::Danger => {
            let tint = t.danger.gamma_multiply(if hovered { 0.26 } else { 0.16 });
            p.rect(rect, radius, tint.gamma_multiply(o), Stroke::new(1.0, t.danger.gamma_multiply(0.4 * o)), StrokeKind::Inside);
            t.danger
        }
    };
    icon_label_styled(ui, rect, icon, label, style, gap, fg.gamma_multiply(o));
}

/// The secondary control surface (Orbit mobile's `.btn-secondary`): raised glass swept towards
/// the ramp, with a border (`hot` = hovered or open: brighter, stronger border). `o` is opacity.
pub fn secondary_fill(p: &egui::Painter, rect: Rect, radius: f32, hot: bool, o: f32, t: &Tokens) {
    let (a, b, border) = if hot {
        (t.fx.surface_hover, super::paint::mix(t.fx.agent[1], 0.16, t.fx.surface_raised), t.fx.border_strong)
    } else {
        (t.fx.surface_raised, super::paint::mix(t.fx.agent[1], 0.10, t.fx.surface), t.fx.border)
    };
    gradient_rect(p, rect, radius, &Gradient::even(120.0, &[a, b]).gamma_multiply(o));
    p.rect_stroke(rect, radius, Stroke::new(t.surface.border_subtle, border.gamma_multiply(o)), StrokeKind::Inside);
}

/// Width a [`button`] needs for `label` (padding 12 each side).
pub fn button_width(ui: &Ui, icon: Option<f32>, label: &str) -> f32 {
    12.0 + icon.map_or(0.0, |s| s + 6.0) + galley(ui, label, CONTROL, Color32::WHITE).size().x + 12.0
}

/// Icon + label ([`CONTROL`]) centred in `rect` (clipped to it).
pub fn icon_label(ui: &Ui, rect: Rect, icon: Option<(Icon, f32)>, label: &str, gap: f32, fg: Color32) {
    icon_label_styled(ui, rect, icon, label, CONTROL, gap, fg);
}

fn icon_label_styled(
    ui: &Ui,
    rect: Rect,
    icon: Option<(Icon, f32)>,
    label: &str,
    style: TextStyle,
    gap: f32,
    fg: Color32,
) {
    let icon_w = icon.map_or(0.0, |(_, s)| s + if label.is_empty() { 0.0 } else { gap });
    let g = one_line(ui, label, style, fg, (rect.width() - 8.0 - icon_w).max(1.0));
    let total = icon_w + if label.is_empty() { 0.0 } else { g.size().x };
    let x = rect.center().x - total / 2.0;
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    if let Some((icon, s)) = icon {
        paint_icon(&p, icon, pos2(x + s / 2.0, rect.center().y), s, fg);
    }
    if !label.is_empty() {
        text_left(&p, g, x + icon_w, rect.center().y, fg);
    }
}

/// Section heading: small caps-style muted label with an optional icon and count; the ramp
/// colours it while the section has keyboard focus.
pub fn section_label(ui: &Ui, left: f32, cy: f32, icon: Option<Icon>, text: &str, focused: bool, t: &Tokens) {
    let colour = if focused { t.accent_strong } else { t.muted };
    let mut x = left;
    if let Some(icon) = icon {
        paint_icon(ui.painter(), icon, pos2(x + 6.0, cy), 12.0, colour);
        x += 12.0 + 4.0;
    }
    let g = LABEL.galley(ui, &text.to_uppercase(), colour);
    text_left(ui.painter(), g, x, cy, colour);
}

/// A thin horizontal rule across `x` at `y`.
pub fn hairline(ui: &Ui, x: std::ops::RangeInclusive<f32>, y: f32, t: &Tokens) {
    ui.painter().hline(x, y.round() + 0.5, Stroke::new(1.0, t.border));
}

/// A pill-shaped tag with soft agent tint (`tag_grad`) and `ink` text, centred on `cy`, right
/// edge at `right`. Returns its rect.
pub fn tag(ui: &Ui, right: f32, cy: f32, text: &str, grad: &Gradient, ink: Color32) -> Rect {
    let g = galley(ui, text, TAG, ink);
    let size = vec2(g.size().x + 12.0, g.size().y + 2.0);
    let rect = Rect::from_min_size(pos2(right - size.x, cy - size.y / 2.0), size);
    gradient_rect(ui.painter(), rect, size.y / 2.0, grad);
    text_left(ui.painter(), g, rect.left() + 6.0, cy, ink);
    rect
}

/// Widest a single column in a [`KeyCard`] gets.
const KEY_CARD_W: f32 = 330.0;
const CARD_PAD: f32 = 12.0;
const CARD_COL_GAP: f32 = 12.0;
const CARD_ROW_GAP: f32 = 4.0;
/// Horizontal gap between side-by-side columns in a multi-column [`KeyCard`].
const CARD_GROUP_GAP: f32 = 16.0;
/// Minimum inner width of each column when laying out multiple columns.
const MIN_COL_W: f32 = 160.0;

struct KeyColumn {
    rows: Vec<(Arc<egui::Galley>, Arc<egui::Galley>)>,
    key_w: f32,
    width: f32,
    height: f32,
}

impl KeyColumn {
    fn lay(ui: &Ui, rows: &[(&str, &str)], max_w: f32, t: &Tokens) -> Self {
        let keys: Vec<_> =
            rows.iter().map(|(key, _)| CODE_LINE.galley_wrapped(ui, key, t.accent_strong, max_w * 0.5)).collect();
        let key_w = keys.iter().fold(0.0f32, |w, g| w.max(g.size().x));
        let what_max = (max_w - key_w - CARD_COL_GAP).max(40.0);
        let rows: Vec<_> = keys
            .into_iter()
            .zip(rows)
            .map(|(key, (_, what))| (key, META.galley_wrapped(ui, what, t.text2, what_max)))
            .collect();
        let what_w = rows.iter().fold(0.0f32, |w, r| w.max(r.1.size().x));
        let width = (key_w + CARD_COL_GAP + what_w).ceil();
        let height: f32 = rows.iter().map(|r| r.0.size().y.max(r.1.size().y) + CARD_ROW_GAP).sum();
        Self { rows, key_w, width, height }
    }

    fn paint(self, p: &egui::Painter, left: f32, top: f32, t: &Tokens) {
        let mut y = top;
        for (key, what) in self.rows {
            let h = key.size().y.max(what.size().y);
            p.galley(pos2(left, y), key, t.accent_strong);
            p.galley(pos2(left + self.key_w + CARD_COL_GAP, y), what, t.text2);
            y += h + CARD_ROW_GAP;
        }
    }
}

/// A laid out key guide: a titled card of (keys, what they do), as wide as its content, on
/// mobile's popover surface with its drifting menu blobs.
pub struct KeyCard {
    title: Arc<egui::Galley>,
    columns: Vec<KeyColumn>,
    pub size: egui::Vec2,
}

impl KeyCard {
    /// Height needed for the title and at least the first shortcut.
    pub(super) fn min_height(&self) -> f32 {
        let row = self.columns.iter().filter_map(|c| c.rows.first())
            .map(|(key, label)| key.size().y.max(label.size().y))
            .fold(0.0, f32::max);
        (2.0 * CARD_PAD + self.title.size().y + 2.0 * CARD_ROW_GAP + row).min(self.size.y)
    }

    /// At most `max_w` wide (and inside the window): long titles, keys and descriptions wrap.
    pub fn lay(ui: &Ui, title: &str, rows: &[(&str, &str)], max_w: f32, t: &Tokens) -> Self {
        Self::lay_columns(ui, title, rows, max_w, 1, t)
    }

    /// Lays out `rows` across `cols` side-by-side columns, falling back to 1 column when `max_w`
    /// is too narrow for readable columns.
    pub fn lay_columns(ui: &Ui, title: &str, rows: &[(&str, &str)], max_w: f32, cols: usize, t: &Tokens) -> Self {
        let win_w = (ui.ctx().content_rect().width() - 16.0).max(140.0);
        let cols = cols.max(1).min(rows.len().max(1));
        let col_gaps = CARD_GROUP_GAP * cols.saturating_sub(1) as f32;
        let max_total = (KEY_CARD_W * cols as f32 + col_gaps).min(win_w);
        let card_max_w = max_w.min(max_total).max(140.0);
        let inner = (card_max_w - 2.0 * CARD_PAD).max(80.0);
        let cols = if cols > 1 && (inner - col_gaps) / cols as f32 >= MIN_COL_W { cols } else { 1 };
        let col_gaps = CARD_GROUP_GAP * cols.saturating_sub(1) as f32;
        let col_max_w = ((inner - col_gaps) / cols as f32).max(80.0);

        let per_col = rows.len().div_ceil(cols).max(1);
        let columns: Vec<KeyColumn> = if rows.is_empty() {
            Vec::new()
        } else {
            rows.chunks(per_col).map(|chunk| KeyColumn::lay(ui, chunk, col_max_w, t)).collect()
        };
        let used_gaps = CARD_GROUP_GAP * columns.len().saturating_sub(1) as f32;
        let cols_w: f32 = columns.iter().map(|c| c.width).sum::<f32>() + used_gaps;
        let rows_h: f32 = columns.iter().fold(0.0f32, |h, c| h.max(c.height));
        let title = TEXT_BOLD.galley_wrapped(ui, title, t.accent, inner);
        let width = cols_w.max(title.size().x).ceil() + 2.0 * CARD_PAD;
        let height = (2.0 * CARD_PAD + title.size().y + CARD_ROW_GAP + rows_h).ceil();
        Self { title, columns, size: vec2(width, height) }
    }

    pub fn show(self, ui: &mut Ui, t: &Tokens) -> Rect {
        self.show_in(ui, f32::INFINITY, "", t)
    }

    /// Shows the card within `max_h` vertical points: keeps the rounded card shell and title
    /// header intact while scrolling the shortcut rows inside when the card is taller than `max_h`.
    pub fn show_in(self, ui: &mut Ui, max_h: f32, salt: &'static str, t: &Tokens) -> Rect {
        let card_h = self.size.y.min(max_h.max(1.0));
        let (rect, _) = ui.allocate_exact_size(vec2(self.size.x, card_h), Sense::hover());
        // The real clock: the blobs drift (and ask for frames) while the card is shown.
        let env = Env { t: &t.fx, frost: None, busy: false, launching: false, fx: Fx::of(ui.ctx()) };
        let p = ui.painter();
        fx::floating(p, rect, Floating::WorkspacePopover, &env);
        let left = rect.left() + CARD_PAD;
        let title_h = self.title.size().y;
        p.galley(pos2(left, rect.top() + CARD_PAD), self.title, t.accent);
        let rows_top = rect.top() + CARD_PAD + title_h + 2.0 * CARD_ROW_GAP;
        let paint_columns = |p: &egui::Painter, start_x: f32, top: f32, columns: Vec<KeyColumn>| {
            let mut x = start_x;
            for col in columns {
                let col_w = col.width;
                col.paint(p, x, top, t);
                x += col_w + CARD_GROUP_GAP;
            }
        };
        if self.size.y <= card_h + 0.5 {
            paint_columns(p, left, rows_top, self.columns);
        } else {
            let inner = Rect::from_min_max(
                pos2(left, rows_top),
                pos2(rect.right() - CARD_PAD, (rect.bottom() - CARD_PAD).max(rows_top)),
            );
            if inner.is_positive() {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
                child.set_clip_rect(inner.intersect(ui.clip_rect()));
                egui::ScrollArea::vertical()
                    .id_salt(salt)
                    .min_scrolled_height(0.0)
                    .max_height(inner.height())
                    .show(&mut child, |ui| {
                        let rows_h: f32 = self.columns.iter().fold(0.0f32, |h, c| h.max(c.height));
                        let (r, _) = ui.allocate_exact_size(vec2(inner.width(), rows_h), Sense::hover());
                        paint_columns(ui.painter(), r.left(), r.top(), self.columns);
                    });
            }
        }
        rect
    }
}
