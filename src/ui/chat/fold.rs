//! Mobile's collapsible section pills (`android-egui/src/chat_fold.rs`, copied): the 28 px pill,
//! the files filter pill and the three-state file list. Open state is kept per message in
//! egui's temporary data.

use egui::{Color32, Id, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::super::fx::{self, Fx};
use super::super::icons::{Icon, paint_icon};
use super::super::paint::fade;
use super::super::style::Tokens;
use super::super::typography::{CONTROL, PATH_VALUE};

/// A coloured tag before the chevron (`+12`, `1 running`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Badge {
    pub text: String,
    pub color: Color32,
}

/// What a pill shows.
#[derive(Debug, Clone, Copy)]
pub struct Pill<'a> {
    pub icon: Icon,
    pub tone: Color32,
    pub label: &'a str,
    pub badges: &'a [Badge],
    /// A live dot before the label.
    pub pulse: Option<(Color32, Fx)>,
}

/// A section pill; `Some(open)` has a chevron and is clickable. Returns whether it was clicked.
pub fn pill(ui: &mut Ui, chevron: Option<bool>, pill: Pill<'_>) -> bool {
    let Pill { icon, tone, label, badges, pulse } = pill;
    let label_g = CONTROL.galley(ui, label, tone);
    let tags: Vec<_> =
        badges.iter().map(|b| (PATH_VALUE.galley(ui, &b.text, b.color), b.color)).collect();
    let pulse_w = if pulse.is_some() { 12.0 } else { 0.0 };
    let tags_w: f32 = tags.iter().map(|(g, _)| 6.0 + g.size().x).sum();
    let chev_w = if chevron.is_some() { 18.0 } else { 0.0 };
    let natural = 12.0 + 18.0 + pulse_w + label_g.size().x + tags_w + chev_w + 12.0;
    let width = natural.min(ui.available_width().max(48.0));

    let sense = if chevron.is_some() { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 28.0), sense);
    match chevron {
        Some(open) => {
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, label))
        }
        None => resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, label)),
    }
    let hot = chevron.is_some() && resp.hovered();
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let p = ui.painter();
    let cy = rect.center().y;
    p.rect(
        rect,
        14.0,
        fade(tone, if hot { 0.18 } else { 0.10 }),
        Stroke::new(1.0, fade(tone, 0.50)),
        StrokeKind::Inside,
    );
    let mut x = rect.left() + 12.0;
    paint_icon(p, icon, pos2(x + 6.5, cy), 13.0, tone);
    x += 18.0;
    let chev_x = rect.right() - 18.5;
    let end = if chevron.is_some() { chev_x - 11.5 } else { rect.right() - 12.0 }.max(x);
    let clip = Rect::from_min_max(pos2(x, rect.top()), pos2(end, rect.bottom()));
    let cp = p.with_clip_rect(p.clip_rect().intersect(clip));
    if let Some((dot, clock)) = pulse {
        fx::dot_pulse(&cp, pos2(x + 3.5, cy), dot, clock);
        x += 12.0;
    }
    let label_w = label_g.size().x;
    cp.galley(pos2(x, cy - label_g.size().y / 2.0), label_g, tone);
    x += label_w;
    for (g, color) in tags {
        x += 6.0;
        let w = g.size().x;
        cp.galley(pos2(x, cy - g.size().y / 2.0), g, color);
        x += w;
    }
    match chevron {
        Some(open) => {
            let mark = if open { Icon::ChevronDown } else { Icon::ChevronRight };
            paint_icon(p, mark, pos2(chev_x, cy), 13.0, tone);
            resp.clicked()
        }
        None => false,
    }
}

/// A pill that opens and closes (closed at first). Returns whether it is open.
pub fn toggle(ui: &mut Ui, salt: &str, content: Pill<'_>) -> bool {
    let id = ui.make_persistent_id(salt);
    let mut open = get(ui, id, false);
    if pill(ui, Some(open), content) {
        open = !open;
        set(ui, id, open);
    }
    open
}

pub fn get<T: Copy + Send + Sync + 'static>(ui: &Ui, id: Id, default: T) -> T {
    ui.ctx().data(|d| d.get_temp::<T>(id)).unwrap_or(default)
}

pub fn set<T: Copy + Send + Sync + 'static>(ui: &Ui, id: Id, value: T) {
    ui.ctx().data_mut(|d| d.insert_temp(id, value));
}

/// The "Changed only" filter pill (same height and radius as [`pill`]).
pub fn filter(ui: &mut Ui, active: bool, tone: Color32, label: &str, t: &Tokens) -> bool {
    let icon_w = if active { 16.0 } else { 0.0 };
    let natural = 20.0 + icon_w + CONTROL.galley(ui, label, tone).size().x;
    let (rect, resp) = ui.allocate_exact_size(
        vec2(natural.min(ui.available_width().max(48.0)), 28.0),
        Sense::click(),
    );
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, label));
    let hot = resp.hovered();
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let (fill, border, ink) = if active {
        (fade(tone, if hot { 0.22 } else { 0.14 }), fade(tone, 0.55), tone)
    } else {
        (if hot { t.hover } else { t.raised }, t.border_strong, if hot { t.text } else { t.text2 })
    };
    let g = CONTROL.galley(ui, label, ink);
    let p = ui.painter();
    let cy = rect.center().y;
    p.rect(rect, 14.0, fill, Stroke::new(1.0, border), StrokeKind::Inside);
    let mut x = rect.left() + 10.0;
    if active {
        paint_icon(p, Icon::Check, pos2(x + 6.0, cy), 12.0, ink);
        x += 16.0;
    }
    p.galley(pos2(x, cy - g.size().y / 2.0), g, ink);
    resp.clicked()
}

/// How much of a file list shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FilesMode {
    #[default]
    Collapsed,
    /// Only written and edited files.
    ChangedOnly,
    Expanded,
}

impl FilesMode {
    /// Whether a file shows, given whether it was changed.
    pub fn shows(self, changed: bool) -> bool {
        match self {
            Self::Collapsed => false,
            Self::ChangedOnly => changed,
            Self::Expanded => true,
        }
    }

    /// After a click on the main pill: closed if anything showed, else fully open.
    pub fn toggle_main(self, modified: usize) -> Self {
        let showing = match self {
            Self::Collapsed => false,
            Self::ChangedOnly => modified > 0,
            Self::Expanded => true,
        };
        if showing { Self::Collapsed } else { Self::Expanded }
    }

    pub fn toggle_changed_only(self) -> Self {
        if self == Self::ChangedOnly { Self::Expanded } else { Self::ChangedOnly }
    }
}
