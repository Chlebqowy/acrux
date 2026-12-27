//! The Settings controls, copied from Orbit mobile (`android-egui/src/settings_ui.rs`:
//! `section`, `section_head`, `field`, `hint`, `pbox`, `peer_pill`, `segmented`,
//! `checkbox_row`, `input`, `color_field`, `pre`) and sized for a mouse (32-36 pt, not 44).

use egui::{Color32, Rect, Response, Sense, Shape, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, pos2, vec2};

use super::super::super::tip::Tip;
use crate::ui::flags::{self, Flag};
use crate::ui::fx;
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::paint::{fade, gradient_rect, text_left};
use crate::ui::style::{S2, S3, Tokens, alpha};
use crate::ui::tool::{Category, tone};
use crate::ui::typography::{CODE, CODE_LINE, CONTROL, INPUT, TEXT, TITLE};
use crate::ui::widgets::{Btn, button_width, paint_button};

const FIELD_H: f32 = 34.0;
const PILL_H: f32 = 30.0;

fn text_block(ui: &mut Ui, g: std::sync::Arc<egui::Galley>, colour: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
    ui.painter().galley(r.min, g, colour);
}

/// `.field-hint`: wrapped muted text.
pub fn hint(ui: &mut Ui, text: &str, t: &Tokens) {
    let g = TEXT.galley_wrapped(ui, text, t.muted, ui.available_width());
    text_block(ui, g, t.muted);
}

/// A line of text in `colour` (status lines, errors).
pub fn note(ui: &mut Ui, text: &str, colour: Color32) {
    let g = TEXT.galley_wrapped(ui, text, colour, ui.available_width());
    text_block(ui, g, colour);
}

/// `.field-label`.
pub fn label(ui: &mut Ui, text: &str, t: &Tokens) {
    let g = CONTROL.galley_wrapped(ui, text, t.text2, ui.available_width());
    text_block(ui, g, t.text2);
}

/// `.field`: label and control, gap 4.
pub fn field<R>(ui: &mut Ui, text: &str, t: &Tokens, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        label(ui, text, t);
        add(ui)
    })
    .inner
}

/// `.sync-section` with its `.settings-section-head`: a rule, a tinted icon tile, the title and
/// its subtitle, then the content.
pub fn section(ui: &mut Ui, category: Category, icon: Icon, title: &str, sub: &str, t: &Tokens, add: impl FnOnce(&mut Ui)) {
    let w = ui.available_width();
    // No rule above the first section of a tab.
    if ui.cursor().top() > ui.max_rect().top() + S3 + 1.0 {
        ui.add_space(S2);
        crate::ui::widgets::hairline(ui, ui.max_rect().left()..=ui.max_rect().left() + w, ui.cursor().top(), t);
        ui.add_space(S3);
    }
    section_head(ui, tone(category, t).0, icon, title, sub, t);
    ui.add_space(S2);
    add(ui);
}

/// `.settings-section-head`: a 36 pt icon tile tinted with `colour`, the title and its subtitle.
pub fn section_head(ui: &mut Ui, colour: Color32, icon: Icon, title: &str, sub: &str, t: &Tokens) {
    let w = ui.available_width();
    let tg = TITLE.galley_wrapped(ui, title, t.text, w - 48.0);
    let sg = (!sub.is_empty()).then(|| TEXT.galley_wrapped(ui, sub, t.muted, w - 48.0));
    let text_h = tg.size().y + sg.as_ref().map_or(0.0, |g| g.size().y);
    let (r, _) = ui.allocate_exact_size(vec2(w, text_h.max(36.0)), Sense::hover());
    let tile = Rect::from_min_size(pos2(r.left(), r.center().y - 18.0), vec2(36.0, 36.0));
    ui.painter().rect_filled(tile, t.surface.tile_radius(), fade(colour, 0.2));
    paint_icon(ui.painter(), icon, tile.center(), 16.0, colour);
    let x = tile.right() + S3;
    let y = r.center().y - text_h / 2.0;
    let title_h = tg.size().y;
    ui.painter().galley(pos2(x, y), tg, t.text);
    if let Some(g) = sg {
        ui.painter().galley(pos2(x, y + title_h), g, t.muted);
    }
}

/// `.pairing-box`: a bordered surface around related controls.
pub fn boxed(ui: &mut Ui, t: &Tokens, add: impl FnOnce(&mut Ui)) {
    boxed_in(ui, t, None, add);
}

/// [`boxed`] in the colour of what it is about.
pub fn boxed_in(ui: &mut Ui, t: &Tokens, tint: Option<egui::Color32>, add: impl FnOnce(&mut Ui)) {
    let slot = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new().inner_margin(S3 as i8).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
    let r = inner.response.rect;
    let rad = t.surface.ctrl_radius;
    ui.painter().set(
        slot,
        Shape::Vec(vec![
            Shape::rect_filled(r, rad, alpha(tint.unwrap_or(t.text), if tint.is_some() { 0.07 } else { 0.04 })),
            Shape::rect_stroke(r, rad, Stroke::new(t.surface.border_subtle, tint.map_or(t.border, |c| alpha(c, 0.4))), StrokeKind::Inside),
        ]),
    );
}

/// A wrapping row of controls (`.sync-actions` / `.peer-pills`).
pub fn row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(S2, S2);
        add(ui)
    })
    .inner
}

/// A button as wide as its label.
pub fn button(ui: &mut Ui, kind: Btn, icon: Option<Icon>, text: &str, enabled: bool, t: &Tokens) -> bool {
    let w = button_width(ui, icon.map(|_| 14.0), text);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, PILL_H), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text));
    paint_button(ui, &resp, rect, kind, t.surface.ctrl_radius, icon.map(|i| (i, 14.0)), text, enabled, t);
    enabled && resp.clicked()
}

/// `.peer-pill-btn` / `.settings-tab`: the fill gradient when selected, else outlined.
pub fn pill(ui: &mut Ui, icon: Option<Icon>, text: &str, selected: bool, t: &Tokens) -> bool {
    pill_with(ui, icon, None, text, selected, t)
}

/// [`pill`] with a flag in front of the text.
pub fn flag_pill(ui: &mut Ui, flag: Option<Flag>, text: &str, selected: bool, t: &Tokens) -> bool {
    pill_with(ui, None, flag, text, selected, t)
}

fn pill_with(ui: &mut Ui, icon: Option<Icon>, flag: Option<Flag>, text: &str, selected: bool, t: &Tokens) -> bool {
    let lead = if flag.is_some() { 20.0 } else { icon.map_or(0.0, |_| 18.0) };
    let w = 24.0 + lead + CONTROL.galley(ui, text, t.text).size().x;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, PILL_H), Sense::click());
    let name = if icon == Some(Icon::Plus) { format!("+ {text}") } else { text.to_owned() };
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, &name));
    let fg = selection_surface(ui, rect, &resp, selected, true, t);
    let mut x = rect.left() + 12.0;
    if let Some(icon) = icon {
        paint_icon(ui.painter(), icon, pos2(x + 6.0, rect.center().y), 12.0, fg);
    }
    if let Some(flag) = flag {
        flags::paint(ui.painter(), flag, pos2(x + 7.0, rect.center().y), 16.0);
    }
    x += lead;
    text_left(ui.painter(), CONTROL.galley(ui, text, fg), x, rect.center().y, fg);
    resp.clicked()
}

/// The surface of a choice: filled when selected, else (`outlined`) bordered. Returns the text
/// colour.
pub fn selection_surface(ui: &Ui, rect: Rect, resp: &Response, selected: bool, outlined: bool, t: &Tokens) -> Color32 {
    let p = ui.painter();
    let radius = t.surface.pill_radius(rect.height());
    if resp.has_focus() {
        p.rect_stroke(rect.expand(1.5), crate::ui::fx::grow_radius(radius, 1.5), Stroke::new(1.5, t.accent_strong), StrokeKind::Outside);
    }
    if selected {
        let shadow = if let Some(tint) = t.surface.shadow_tint {
            let [ox, oy] = t.surface.shadow_offset;
            fx::BoxShadow::new(ox, oy, 8.0, 0.0, tint)
        } else {
            fx::BoxShadow::new(0.0, 2.0, 10.0, 0.0, alpha(t.fx.agent[1], 0.35))
        };
        fx::box_shadows(p, rect, radius, &[shadow]);
        gradient_rect(p, rect, radius, &t.fill_grad());
        return t.on_fill;
    }
    if outlined {
        let line = if resp.hovered() { t.border_strong } else { t.border };
        p.rect(rect, radius, alpha(t.text, 0.05), Stroke::new(t.surface.border_subtle, line), StrokeKind::Inside);
    } else if resp.hovered() {
        p.rect_filled(rect, radius, t.hover);
    }
    if resp.hovered() { t.text } else { t.text2 }
}

/// Pills for one choice of `options`; returns whether it changed.
pub fn choice(ui: &mut Ui, options: &[&str], selected: &mut usize, t: &Tokens) -> bool {
    let mut changed = false;
    row(ui, |ui| {
        for (i, option) in options.iter().enumerate() {
            if pill(ui, None, option, *selected == i, t) && *selected != i {
                *selected = i;
                changed = true;
            }
        }
    });
    changed
}

/// `.segmented`: equal buttons in one track; returns whether the choice changed.
pub fn segmented(ui: &mut Ui, options: &[&str], selected: &mut usize, t: &Tokens) -> bool {
    if options.is_empty() {
        return false;
    }
    let slot = (ui.available_width() - 6.0) / options.len() as f32 - 2.0;
    if options.iter().any(|label| CONTROL.galley(ui, label, t.text).size().x + S2 > slot) {
        let before = *selected;
        row(ui, |ui| {
            for (i, label) in options.iter().enumerate() {
                if pill(ui, None, label, *selected == i, t) {
                    *selected = i;
                }
            }
        });
        return before != *selected;
    }
    let (track, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
    ui.painter().rect(
        track,
        t.surface.pill_radius(38.0),
        alpha(t.text, 0.05),
        Stroke::new(t.surface.border_subtle, t.border),
        StrokeKind::Inside,
    );
    let inner = track.shrink(4.0);
    let w = (inner.width() - 2.0 * (options.len() - 1) as f32) / options.len() as f32;
    let mut changed = false;
    for (i, option) in options.iter().enumerate() {
        let r = Rect::from_min_size(pos2(inner.left() + i as f32 * (w + 2.0), inner.top()), vec2(w, inner.height()));
        let each = ui.interact(r, resp.id.with(i), Sense::click());
        let sel = *selected == i;
        each.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, sel, *option));
        let fg = selection_surface(ui, r, &each, sel, false, t);
        let g = CONTROL.galley(ui, option, fg);
        ui.painter().galley(r.center() - g.size() / 2.0, g, fg);
        if each.clicked() && !sel {
            *selected = i;
            changed = true;
        }
    }
    changed
}

/// `segmented` for a yes/no setting (`options` = [false, true]).
#[allow(dead_code)]
pub fn switch(ui: &mut Ui, options: [&str; 2], value: &mut bool, t: &Tokens) {
    let mut i = usize::from(*value);
    if segmented(ui, &options, &mut i, t) {
        *value = i == 1;
    }
}

/// The 18 pt box of [`checkbox`].
pub fn paint_checkbox(p: &egui::Painter, b: Rect, checked: bool, hovered: bool, t: &Tokens) {
    if checked {
        p.rect_filled(b, 4.0, t.fill[0]);
        let tick = vec![
            pos2(b.left() + 4.0, b.center().y + 0.5),
            pos2(b.left() + 7.5, b.bottom() - 4.5),
            pos2(b.right() - 3.5, b.top() + 4.5),
        ];
        p.add(Shape::line(tick, Stroke::new(2.2, t.on_fill)));
    } else {
        let line = if hovered { t.accent } else { t.border_strong };
        p.rect(b, 4.0, alpha(t.text, 0.05), Stroke::new(1.5, line), StrokeKind::Inside);
    }
}

/// `.checkbox-row`: an 18 px box and its label. Returns whether it changed.
pub fn checkbox(ui: &mut Ui, checked: &mut bool, text: &str, t: &Tokens) -> bool {
    let w = ui.available_width();
    let g = TEXT.galley_wrapped(ui, text, t.text, w - 26.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, g.size().y.max(28.0)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *checked, text));
    let p = ui.painter();
    let b = Rect::from_min_size(pos2(rect.left(), rect.center().y - 9.0), vec2(18.0, 18.0));
    if resp.has_focus() {
        p.rect_stroke(b.expand(2.0), 5.0, Stroke::new(1.5, t.accent_strong), StrokeKind::Outside);
    }
    paint_checkbox(p, b, *checked, resp.hovered(), t);
    p.galley(pos2(b.right() + S2, rect.center().y - g.size().y / 2.0), g, t.text);
    if resp.clicked() {
        *checked = !*checked;
    }
    resp.clicked()
}

/// What a text field holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Text,
    /// Paths, URLs, branches: mono.
    Code,
    /// Tokens: hidden, with a reveal button.
    Secret,
}

/// A `.text-input` filling the width. `name` labels it for accessibility and keeps its id.
pub fn input(ui: &mut Ui, name: &str, value: &mut String, placeholder: &str, kind: Input, t: &Tokens) -> Response {
    input_w(ui, ui.available_width(), name, value, placeholder, kind, t)
}

pub fn input_w(ui: &mut Ui, w: f32, name: &str, value: &mut String, placeholder: &str, kind: Input, t: &Tokens) -> Response {
    let (rect, outer) = ui.allocate_exact_size(vec2(w, FIELD_H), Sense::hover());
    let slot = ui.painter().add(Shape::Noop);
    let font = match kind {
        Input::Code => CODE_LINE.font_id(),
        Input::Text | Input::Secret => INPUT.font_id(),
    };
    let reveal_id = outer.id.with("reveal");
    let revealed = ui.data(|d| d.get_temp::<bool>(reveal_id)).unwrap_or(false);
    let eye_w = if kind == Input::Secret { FIELD_H } else { S2 };
    let inner = Rect::from_min_max(pos2(rect.left() + 10.0, rect.top()), pos2(rect.right() - eye_w, rect.bottom()));
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)));
    child.set_clip_rect(inner.intersect(ui.clip_rect()));
    let resp = child.add(
        TextEdit::singleline(value)
            .id_salt(name)
            .font(font.clone())
            .text_color(t.text)
            .password(kind == Input::Secret && !revealed)
            .hint_text(egui::RichText::new(placeholder).font(font).color(t.muted))
            .frame(egui::Frame::NONE)
            .desired_width(inner.width()),
    );
    child.ctx().accesskit_node_builder(resp.id, |node| node.set_label(name));
    if kind == Input::Secret {
        let eye = Rect::from_min_max(pos2(inner.right(), rect.top()), rect.max).shrink(3.0);
        let r = ui.interact(eye, reveal_id.with("button"), Sense::click());
        let tip = if revealed { "Hide" } else { "Show" };
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{tip} {name}")));
        let icon = if revealed { Icon::EyeOff } else { Icon::Eye };
        paint_icon(ui.painter(), icon, eye.center(), 15.0, if r.hovered() { t.text } else { t.text2 });
        if r.tip(tip).clicked() {
            ui.data_mut(|d| d.insert_temp(reveal_id, !revealed));
        }
    }
    let focused = resp.has_focus();
    let rad = t.surface.ctrl_radius;
    let bw = if focused { t.surface.border_width } else { t.surface.border_subtle };
    let mut shapes = vec![
        Shape::rect_filled(rect, rad, t.code),
        Shape::rect_stroke(rect, rad, Stroke::new(bw, if focused { t.accent } else { t.border }), StrokeKind::Inside),
    ];
    if focused {
        shapes.push(Shape::rect_stroke(rect, rad, Stroke::new(3.0, t.soft[1]), StrokeKind::Outside));
    }
    ui.painter().set(slot, Shape::Vec(shapes));
    resp
}

/// Multiline `.text-input` matching Naron mobile's `input_multiline`, wrapping across `rows` lines.
pub fn input_multiline(
    ui: &mut Ui,
    name: &str,
    value: &mut String,
    placeholder: &str,
    rows: usize,
    t: &Tokens,
) -> Response {
    let font = INPUT.font_id();
    let line_h = (font.size * 1.4).round();
    let pad_y = 10.0;
    let h = line_h * rows.max(2) as f32 + pad_y * 2.0;
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let slot = ui.painter().add(Shape::Noop);
    let inner = Rect::from_min_max(
        pos2(rect.left() + 10.0, rect.top() + pad_y),
        pos2(rect.right() - 10.0, rect.bottom() - pad_y),
    );
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
    child.set_clip_rect(inner.intersect(ui.clip_rect()));
    let resp = child.add(
        TextEdit::multiline(value)
            .id_salt(name)
            .font(font.clone())
            .text_color(t.text)
            .hint_text(egui::RichText::new(placeholder).font(font).color(t.muted))
            .frame(egui::Frame::NONE)
            .desired_rows(rows.max(2))
            .desired_width(inner.width()),
    );
    child.ctx().accesskit_node_builder(resp.id, |node| node.set_label(name));
    let focused = resp.has_focus();
    let rad = t.surface.ctrl_radius;
    let bw = if focused { t.surface.border_width } else { t.surface.border_subtle };
    let mut shapes = vec![
        Shape::rect_filled(rect, rad, t.code),
        Shape::rect_stroke(rect, rad, Stroke::new(bw, if focused { t.accent } else { t.border }), StrokeKind::Inside),
    ];
    if focused {
        shapes.push(Shape::rect_stroke(rect, rad, Stroke::new(3.0, t.soft[1]), StrokeKind::Outside));
    }
    ui.painter().set(slot, Shape::Vec(shapes));
    resp
}

/// A field and a button on one row (`.auth-inline-form`); true when submitted (click or Enter).
pub fn inline_form(ui: &mut Ui, name: &str, value: &mut String, placeholder: &str, action: &str, t: &Tokens) -> bool {
    let bw = button_width(ui, None, action);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = S2;
        let w = (ui.available_width() - bw - S2).max(60.0);
        let field = input_w(ui, w, name, value, placeholder, Input::Code, t);
        let submitted = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let can = !value.trim().is_empty();
        (button(ui, Btn::Secondary, None, action, can, t) || submitted) && can
    })
    .inner
}

/// `#rrggbb` to a colour.
pub fn hex_colour(value: &str) -> Option<Color32> {
    crate::orbit::theme::parse_hex(value).map(|(r, g, b)| Color32::from_rgb(r, g, b))
}

/// `.color-field`: label, hex field and swatch.
pub fn colour_field(ui: &mut Ui, name: &str, value: &mut String, t: &Tokens) {
    colour_field_or(ui, name, value, None, t);
}

/// [`colour_field`] that may stay empty when a `default` (`#rrggbb`) is given: the field then
/// shows it as its hint and the swatch its colour.
pub fn colour_field_or(ui: &mut Ui, name: &str, value: &mut String, default: Option<&str>, t: &Tokens) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = S2;
        let (r, _) = ui.allocate_exact_size(vec2(84.0, FIELD_H), Sense::hover());
        text_left(ui.painter(), TEXT.galley(ui, name, t.text2), r.left(), r.center().y, t.text2);
        let input_width = (ui.available_width() - 34.0 - S2).clamp(60.0, 110.0);
        input_w(ui, input_width, name, value, default.unwrap_or("#rrggbb"), Input::Code, t);
        let (sw, _) = ui.allocate_exact_size(vec2(34.0, FIELD_H), Sense::hover());
        let sw = sw.shrink2(vec2(2.0, 5.0));
        let unset = value.trim().is_empty().then(|| default.and_then(hex_colour)).flatten();
        let colour = unset.or_else(|| hex_colour(value));
        let line = if colour.is_some() { t.border_strong } else { t.danger };
        ui.painter().rect(sw, 4.0, colour.unwrap_or(Color32::TRANSPARENT), Stroke::new(1.0, line), StrokeKind::Inside);
    });
}

/// `.tool-pre`: a code box.
pub fn pre(ui: &mut Ui, text: &str, t: &Tokens) {
    code_box(ui, t, |ui| code_text(ui, text, t));
}

/// [`pre`] for a growing log: at most `max_h` tall, scrolled to its end.
pub fn pre_log(ui: &mut Ui, id: &str, text: &str, max_h: f32, t: &Tokens) {
    code_box(ui, t, |ui| {
        egui::ScrollArea::vertical()
            .id_salt(id)
            .max_height(max_h - 18.0)
            .min_scrolled_height(max_h - 18.0)
            .auto_shrink([false, true])
            .stick_to_bottom(true)
            .show(ui, |ui| code_text(ui, text, t));
    });
}

fn code_text(ui: &mut Ui, text: &str, t: &Tokens) {
    let g = CODE.galley_wrapped(ui, text, t.text2, ui.available_width());
    text_block(ui, g, t.text2);
}

fn code_box(ui: &mut Ui, t: &Tokens, add: impl FnOnce(&mut Ui)) {
    let slot = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new().inner_margin(egui::Margin::symmetric(S3 as i8, S2 as i8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
    let r = inner.response.rect;
    let rad = t.surface.ctrl_radius;
    ui.painter().set(
        slot,
        Shape::Vec(vec![
            Shape::rect_filled(r, rad, t.code),
            Shape::rect_stroke(r, rad, Stroke::new(t.surface.border_subtle, t.border), StrokeKind::Inside),
        ]),
    );
}

/// A label/value row (the version grid, the shortcut list). The value is mono.
pub fn pair(ui: &mut Ui, key: &str, value: &str, t: &Tokens) {
    let w = ui.available_width();
    let key_w = (w * 0.42).min(200.0);
    let v = CODE_LINE.galley_wrapped(ui, value, t.text, w - key_w - S2);
    let k = TEXT.galley_wrapped(ui, key, t.text2, key_w);
    let h = v.size().y.max(k.size().y).max(20.0);
    let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    ui.painter().galley(pos2(r.left(), r.center().y - k.size().y / 2.0), k, t.text2);
    ui.painter().galley(pos2(r.left() + key_w + S2, r.center().y - v.size().y / 2.0), v, t.text);
}
