//! The home screen of a fresh agent (an empty conversation): the orbiting planet, the agent's
//! name and model, then four suggestions, or what to do when its CLI isn't installed.
//! Copied from Orbit mobile's `empty_chat` (`agy-pocket/android-egui/src/lib.rs`).

mod planet;

use egui::{Align, Color32, CursorIcon, Layout, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::orbit::agents::AgentAvailability;
use crate::orbit::backend::BackendKind;
use crate::orbit::core::Cmd;
use crate::orbit::state::{AppState, ConnectionState};
use crate::ui::fx::{self, Env, Floating, Fx};
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::paint::{Gradient, fade, gradient_rect};
use crate::ui::style::{R_SM, Tokens};
use crate::ui::tool::{self, Category};
use crate::ui::typography::{CODE_LINE, HERO, ITEM, TEXT, TEXT_BOLD, TITLE};
use crate::ui::{stream, widgets};

/// Title, prompt sent on click, tone and icon.
const SUGGESTIONS: [(&str, &str, Category, Icon); 4] = [
    (
        "Map this repo",
        "Give me a quick map of this repository: main modules, entry points and how data flows between them.",
        Category::Read,
        Icon::File,
    ),
    (
        "Run the tests",
        "Find and run the test suite, then summarise any failures and propose fixes.",
        Category::Exec,
        Icon::Terminal,
    ),
    ("Review my diff", "Review the uncommitted git diff for bugs and risky changes.", Category::Search, Icon::Search),
    (
        "Plan a feature",
        "Help me plan a new feature step by step before touching any code. Ask me what it should do first.",
        Category::Edit,
        Icon::Pencil,
    ),
];

/// The prompt of the `i`th suggestion (for its command).
pub fn suggestion(i: usize) -> Option<&'static str> {
    SUGGESTIONS.get(i).map(|s| s.1)
}

const CARD_H: f32 = 40.0;
const GAP: f32 = 8.0;

/// Draw the home screen into the (empty) conversation column. Returns commands for clicks.
pub fn show(ui: &mut Ui, s: &AppState, t: &Tokens) -> Vec<Cmd> {
    let mut cmds = Vec::new();
    // The viewport left below the cursor (inside the scroll area's row `available_height` is one line).
    let avail_h = ui.clip_rect().bottom() - ui.cursor().top();
    let compact = avail_h < 240.0;
    let size = if compact {
        (avail_h * 0.32 - 8.0).clamp(56.0, 80.0)
    } else {
        (avail_h * 0.42 - 24.0).clamp(88.0, planet::LARGE)
    };
    // A missing status (demo tabs) counts as installed.
    let missing = s
        .agent_registry
        .get(s.backend)
        .filter(|a| a.availability == AgentAvailability::NotInstalled);
    let extra = if missing.is_some() {
        230.0
    } else if ui.available_width() < 360.0 {
        292.0
    } else {
        196.0
    };
    ui.add_space(if compact { 4.0 } else { ((avail_h - size - extra) * 0.36).max(8.0) });
    let clock = Fx::at(ui.input(|i| i.time), Fx::mode(ui.ctx()));

    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = if compact { 6.0 } else { 12.0 };
        let (scene, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
        planet::paint(ui.painter(), scene.center(), size, size < 130.0, s.backend, t.fx.agent, clock);
        heading(ui, s, t);
        if s.connection != ConnectionState::Connected {
            let label = format!("{} {}", s.connection.symbol(), s.connection.label());
            centered_text(ui, &label, TEXT, stream::conn_color(s, t), 340.0);
        }
        match missing {
            Some(agent) => setup_callout(ui, s.backend, agent.install_hint, t, clock, &mut cmds),
            None => {
                ui.add_space(4.0);
                suggestions(ui, t, &mut cmds);
            }
        }
    });
    ui.add_space(20.0);
    cmds
}

/// The agent's name over its model pill.
fn heading(ui: &mut Ui, s: &AppState, t: &Tokens) {
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        centered_text(ui, s.backend.label(), HERO, t.ramp_ink[0], f32::INFINITY);

        let max_w = (ui.available_width() - 24.0).max(80.0);
        let model = TEXT_BOLD.galley_ellipsized(ui, s.current_model_name(), t.text, max_w - 40.0);
        let w = (12.0 + 11.0 + 5.0 + model.size().x + 12.0).min(max_w);
        let h = (model.size().y + 6.0).max(24.0);
        let (chip, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        let p = ui.painter();
        p.rect(chip, h / 2.0, t.soft[0], Stroke::new(1.0, t.line), StrokeKind::Inside);
        paint_icon(p, Icon::Bolt, pos2(chip.left() + 17.5, chip.center().y), 11.0, t.accent);
        p.galley(pos2(chip.left() + 28.0, chip.center().y - model.size().y / 2.0), model, t.text);
    });
}

fn centered_text(ui: &mut Ui, text: &str, style: crate::ui::fonts::TextStyle, colour: Color32, max_w: f32) {
    let width = (ui.available_width() - 32.0).min(max_w).max(80.0);
    let galley = style.galley_wrapped(ui, text, colour, width);
    let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, colour);
}

/// The suggestion pills, packed into centred rows (CSS `flex-wrap` + `justify-content`).
fn suggestions(ui: &mut Ui, t: &Tokens, cmds: &mut Vec<Cmd>) {
    let grid_w = (ui.available_width() - 24.0).clamp(160.0, 400.0);
    let mut rows: Vec<(f32, Vec<_>)> = Vec::new();
    for suggestion in SUGGESTIONS {
        let title = ITEM.galley(ui, suggestion.0, t.text);
        let w = (4.0 + 28.0 + GAP + title.size().x + 16.0).min(grid_w);
        match rows.last_mut() {
            Some((row_w, row)) if *row_w + GAP + w <= grid_w => {
                *row_w += GAP + w;
                row.push((suggestion, title, w));
            }
            _ => rows.push((w, vec![(suggestion, title, w)])),
        }
    }
    for (row_w, row) in rows {
        let (area, _) = ui.allocate_exact_size(vec2(row_w, CARD_H), Sense::hover());
        let mut x = area.left();
        for ((name, prompt, category, icon), title, w) in row {
            let rect = Rect::from_min_size(pos2(x, area.top()), vec2(w, CARD_H));
            if card(ui, rect, name, title, tool::tone(category, t).0, icon, t) {
                cmds.push(Cmd::Submit(prompt.to_owned()));
            }
            x += w + GAP;
        }
    }
}

/// One suggestion pill; `true` when clicked.
fn card(ui: &Ui, rect: Rect, name: &str, title: std::sync::Arc<egui::Galley>, tone: Color32, icon: Icon, t: &Tokens) -> bool {
    let r = widgets::interact(ui, rect, name, name, true, None).on_hover_cursor(CursorIcon::PointingHand);
    let draw = if r.is_pointer_button_down_on() { rect.shrink2(rect.size() * 0.02) } else { rect };
    let p = ui.painter();
    p.rect_filled(draw, CARD_H / 2.0, t.fx.glass);
    let clear = Color32::TRANSPARENT;
    let wash = Gradient::new(90.0, &[(0.0, fade(tone, 0.14)), (0.80, clear), (1.0, clear)]);
    gradient_rect(p, draw, CARD_H / 2.0, &wash);
    let edge = if r.hovered() { 0.65 } else { 0.32 };
    p.rect_stroke(draw, CARD_H / 2.0, Stroke::new(1.0, fade(tone, edge)), StrokeKind::Inside);
    let icon_c = pos2(draw.left() + 20.0, draw.center().y);
    p.circle_filled(icon_c, 14.0, fade(tone, 0.18));
    paint_icon(p, icon, icon_c, 14.0, tone);
    p.galley(pos2(draw.left() + 42.0, draw.center().y - title.size().y / 2.0), title, t.text);
    if r.has_focus() {
        widgets::focus_ring(ui, draw, CARD_H / 2.0, t);
    }
    r.clicked()
}

/// The "needs setup" card: how to install the agent's CLI, and a re-check.
fn setup_callout(ui: &mut Ui, backend: BackendKind, hint: &str, t: &Tokens, clock: Fx, cmds: &mut Vec<Cmd>) {
    let name = backend.label();
    let width = (ui.available_width() - 32.0).clamp(160.0, 360.0);
    let env = Env { t: &t.fx, frost: None, busy: false, launching: false, fx: clock };
    ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::LEFT), |ui| {
        // The surface goes under the content, whose height is only known afterwards.
        let slot = ui.painter().add(egui::Shape::Noop);
        let height_id = ui.scope_id().with("setup-height");
        let known: f32 = ui.data(|d| d.get_temp(height_id)).unwrap_or(0.0);
        if known > 0.0 {
            let rect = Rect::from_min_size(ui.cursor().min, vec2(width, known));
            fx::floating(ui.painter(), rect, Floating::UnavailableCallout, &env);
        }
        let inner = egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 12)).show(ui, |ui| {
            ui.set_width((width - 32.0).max(80.0));
            ui.spacing_mut().item_spacing = vec2(GAP, GAP);
            ui.horizontal(|ui| {
                let (icon, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
                ui.painter().rect_filled(icon, R_SM, fade(t.warning, 0.16));
                paint_icon(ui.painter(), Icon::Alert, icon.center(), 15.0, t.warning);
                ui.add(egui::Label::new(TITLE.rich(format!("{name} needs setup")).color(t.text)).wrap());
            });
            let body = if backend == BackendKind::Local {
                "Make sure localcoder or Ollama is running on this computer.".to_owned()
            } else {
                format!("Install the {name} CLI to start chatting.")
            };
            ui.add(egui::Label::new(TEXT.rich(body).color(t.text2)).wrap());
            // Selectable, so copy-on-select takes it to the terminal.
            ui.add(egui::Label::new(CODE_LINE.rich(hint).color(t.text)).wrap().selectable(true));
            let (rect, _) = ui.allocate_exact_size(
                vec2(widgets::button_width(ui, Some(14.0), "Check again"), 30.0),
                Sense::hover(),
            );
            let icon = Some((Icon::Refresh, 14.0));
            if widgets::button(ui, rect, widgets::Btn::Secondary, tool::RADIUS, icon, "Check again", true, t).clicked() {
                cmds.push(Cmd::DetectAgents);
            }
        });
        let rect = inner.response.rect;
        if (rect.height() - known).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(height_id, rect.height()));
            ui.ctx().request_discard("setup callout height");
        }
        if known <= 0.0 {
            let border = Stroke::new(1.0, fx::color_mix(t.warning, 0.36, t.border));
            let corner = egui::CornerRadius::same(14);
            let surface = egui::epaint::RectShape::new(rect, corner, t.fx.glass, border, StrokeKind::Inside);
            ui.painter().set(slot, egui::Shape::Rect(surface));
        }
    });
}
