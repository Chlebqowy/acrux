//! The Issues and Pull requests modes in Acrux's look: a thin layer over the widgets the rest of the
//! app uses. Naron has the same methods over its own.

use std::cell::Cell;
use std::sync::Arc;

use egui::{Color32, Galley, Key, Pos2, Rect, Response, Sense, Ui, pos2, vec2};

use super::api::{FileDiff, State};
use crate::ui::editor::DEFAULT_FONT_SIZE;
use crate::ui::fonts::{Family, TextStyle, Weight};
use crate::ui::fx::{self, Fx};
use crate::ui::git::{self, graph::FileChange};
use crate::ui::icons::paint_icon;
use crate::ui::markdown;
use crate::ui::menus::settings::kit;
use crate::ui::paint::fade;
use crate::ui::style::Tokens;
use crate::ui::tip::Tip;
use crate::ui::tui_key::{self, KEY_H, KeyLook, TuiKey};

pub(crate) use crate::ui::editor::diff::embed::DiffLook;
pub use crate::ui::editor::diff::DiffState;
pub use crate::ui::icons::Icon;

#[derive(Clone, Copy)]
pub enum Type {
    Title,
    Strong,
    Body,
    Small,
    Mono,
}

impl Type {
    fn style(self) -> TextStyle {
        match self {
            Self::Title => TextStyle::new(Family::Display, Weight::W700, 18.0).line_height(1.3),
            Self::Strong => TextStyle::new(Family::Sans, Weight::W600, 13.0).line_height(1.4),
            Self::Body => TextStyle::new(Family::Sans, Weight::W400, 13.0).line_height(1.45),
            Self::Small => TextStyle::new(Family::Sans, Weight::W400, 11.5).line_height(1.4),
            Self::Mono => TextStyle::new(Family::Mono, Weight::W500, 11.5).line_height(1.4),
        }
    }
}

#[derive(Clone, Copy)]
pub enum Hue {
    Primary,
    Read,
    Edit,
    Search,
    Other,
}

pub struct InputOut {
    pub submitted: bool,
}

pub(crate) struct Kit<'a> {
    pub t: &'a Tokens,
    pub fx: Fx,
    pub frost: Option<fx::Frost>,
    /// The linked computer the files are on, for their colours.
    pub peer: Option<&'a str>,
    pub tab: u64,
    pub now: i64,
    /// The tab's folder, first in every mode's toolbar.
    pub folder: &'a str,
    /// Its key was pressed.
    pub pick_folder: &'a Cell<bool>,
}

#[allow(clippy::misnamed_getters)] // The colour names of both apps.
impl Kit<'_> {
    pub fn primary(&self) -> Color32 {
        self.t.text
    }
    pub fn secondary(&self) -> Color32 {
        self.t.text2
    }
    pub fn muted(&self) -> Color32 {
        self.t.muted
    }
    pub fn accent(&self) -> Color32 {
        self.t.ramp_ink[0]
    }
    pub fn success(&self) -> Color32 {
        self.t.success
    }
    pub fn warning(&self) -> Color32 {
        self.t.warning
    }
    pub fn danger(&self) -> Color32 {
        self.t.danger
    }
    pub fn border(&self) -> Color32 {
        self.t.border
    }
    pub fn state(&self, state: State) -> Color32 {
        match state {
            State::Open => self.t.success,
            State::Draft => self.t.muted,
            State::Merged => self.t.purple,
            State::Closed => self.t.danger,
        }
    }
    pub fn now(&self) -> i64 {
        self.now
    }

    pub fn segmented(&self, ui: &mut Ui, labels: &[&str], active: usize) -> Option<usize> {
        tui_key::segmented(ui, self.t, labels, active)
    }

    pub fn key(&self, ui: &mut Ui, label: &str, hue: Hue, icon: Option<Icon>, enabled: bool, tip: &str) -> bool {
        let look = match hue {
            Hue::Primary => KeyLook::Agent,
            Hue::Read => KeyLook::Tone(self.t.info),
            Hue::Edit => KeyLook::Tone(self.t.warning),
            Hue::Search => KeyLook::Tone(self.t.purple),
            Hue::Other => KeyLook::Tone(self.t.text2),
        };
        let mut key = TuiKey::new(label, look).enabled(enabled).max_width(ui.max_rect().width().min(260.0));
        if let Some(icon) = icon {
            key = key.icon(icon, 13.0);
        }
        key.show(ui, self.t).tip(tip).clicked()
    }

    pub fn toolbar(&self, ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui)) {
        tui_key::toolbar(ui, (id, self.tab), |ui| {
            let name = self.folder.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or(self.folder);
            let tip = format!("{}\nChoose the folder of this tab (Ctrl+Shift+O)", self.folder);
            if self.key(ui, &format!("Folder: {name}"), Hue::Other, None, true, &tip) {
                self.pick_folder.set(true);
            }
            add(ui);
        });
    }

    pub fn gap(&self, ui: &mut Ui) {
        ui.add_space(crate::ui::terminal::view::GAP);
    }

    pub fn card(&self, ui: &mut Ui, tint: Option<Color32>, add: impl FnOnce(&mut Ui)) {
        kit::boxed_in(ui, self.t, tint, add);
    }

    pub fn surface(&self, ui: &Ui, rect: Rect) {
        fx::work_surface(ui.painter(), rect, self.t, self.frost, self.fx);
    }

    pub fn empty(&self, ui: &mut Ui, text: &str) {
        git::empty_surface(ui, self.t, self.frost, self.fx, text);
    }

    pub fn selected(&self, ui: &Ui, rect: Rect) {
        fx::selected_line::paint_selected_line(ui.painter(), rect, self.t.fx.agent, self.fx, None);
    }

    pub fn hovered(&self, ui: &Ui, rect: Rect) {
        ui.painter().rect_filled(rect, 6.0, self.t.hover);
    }

    pub fn input(&self, ui: &mut Ui, _id: &str, value: &mut String, hint: &str) -> InputOut {
        let response = kit::input(ui, hint, value, hint, kit::Input::Text, self.t);
        InputOut { submitted: response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) }
    }

    pub fn markdown(&self, ui: &mut Ui, source: &str, highlight: bool) {
        ui.push_id(("markdown", ui.next_auto_id()), |ui| ui.vertical(|ui| markdown::show(ui, source, highlight, self.t)));
    }

    pub fn text(&self, ui: &mut Ui, kind: Type, text: &str, colour: Color32) {
        ui.add(egui::Label::new(kind.style().rich(text).color(colour)).wrap());
    }

    /// A message in the middle of the space that is left.
    pub fn centred(&self, ui: &mut Ui, text: &str) {
        let text = Type::Body.style().rich(text).color(self.t.muted);
        ui.centered_and_justified(|ui| ui.add(egui::Label::new(text).wrap()));
    }

    pub fn inline(&self, ui: &mut Ui, kind: Type, text: &str, colour: Color32) {
        let g = kind.style().galley_wrapped(ui, text, colour, ui.max_rect().width());
        let (r, _) = ui.allocate_exact_size(vec2(g.size().x, g.size().y.max(24.0)), Sense::hover());
        ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, colour);
    }

    /// One line, cut with an ellipsis at `max`.
    pub fn galley(&self, ui: &Ui, kind: Type, text: &str, colour: Color32, max: f32) -> Arc<Galley> {
        kind.style().galley_ellipsized(ui, text, colour, max)
    }

    /// A small label at `pos`; `None` when it doesn't fit before `right`. Returns its width.
    pub fn chip(&self, ui: &Ui, pos: Pos2, right: f32, text: &str, colour: Color32) -> Option<f32> {
        let g = Type::Small.style().galley(ui, text, colour);
        let size = vec2(g.size().x + 12.0, 18.0);
        if pos.x + size.x > right {
            return None;
        }
        self.pill(ui, Rect::from_min_size(pos, size), colour);
        ui.painter().galley(pos2(pos.x + 6.0, pos.y + 9.0 - g.size().y / 2.0), g, colour);
        Some(size.x)
    }

    fn pill(&self, ui: &Ui, r: Rect, colour: Color32) {
        let line = egui::Stroke::new(1.0, fade(colour, 0.35));
        ui.painter().rect(r, self.t.surface.pill_radius(r.height()), fade(colour, 0.12), line, egui::StrokeKind::Inside);
    }

    pub fn badge(&self, ui: &mut Ui, icon: Icon, text: &str, colour: Color32) -> Response {
        let g = Type::Small.style().galley_ellipsized(ui, text, colour, ui.max_rect().width() - 32.0);
        let (r, response) = ui.allocate_exact_size(vec2(g.size().x + 32.0, 24.0), Sense::hover());
        self.pill(ui, r, colour);
        paint_icon(ui.painter(), icon, pos2(r.left() + 14.0, r.center().y), 12.0, colour);
        ui.painter().galley(pos2(r.left() + 23.0, r.center().y - g.size().y / 2.0), g, colour);
        response
    }

    pub fn icon(&self, ui: &Ui, icon: Icon, centre: Pos2, size: f32, colour: Color32) {
        paint_icon(ui.painter(), icon, centre, size, colour);
    }

    /// A checkbox without a visible label. Returns whether it was clicked.
    pub fn tick(&self, ui: &mut Ui, on: bool, label: &str) -> bool {
        let (r, response) = ui.allocate_exact_size(vec2(28.0, KEY_H), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, label));
        kit::paint_checkbox(ui.painter(), Rect::from_center_size(r.center(), vec2(18.0, 18.0)), on, response.hovered(), self.t);
        response.tip("Post this finding with the review").clicked()
    }

    pub fn file(&self, ui: &Ui, rect: Rect, file: &FileDiff, open: bool) {
        let icon = if open { Icon::ChevronDown } else { Icon::ChevronRight };
        paint_icon(ui.painter(), icon, pos2(rect.left() + 10.0, rect.center().y), 12.0, self.t.muted);
        let change = FileChange {
            status: file.status.into(),
            path: file.path.clone(),
            old_path: file.old_path.clone(),
            additions: Some(file.additions as u32),
            deletions: Some(file.deletions as u32),
        };
        git::paint_file_row(ui, Rect::from_min_max(pos2(rect.left() + 18.0, rect.top()), rect.max), &change, false, self.peer, self.t);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn diff(&self, ui: &mut Ui, diff: &mut DiffState, path: &str, old: &str, new: &str, look: &DiffLook, card: &mut dyn FnMut(&mut Ui, u64)) -> Option<u64> {
        crate::ui::editor::diff::embed::show(ui, diff, path, old, new, look, DEFAULT_FONT_SIZE, self.t, card)
    }
}
