//! Tool calls and statuses as Orbit mobile draws them (`android-egui/src/chat.rs`: `show_tool`,
//! `tool_category`, the status chip), shared by the stream's tool cards and the inspector's
//! Tools and Subagents cards. Data and behaviour are Orbit Deck's (`ToolCallRecord`,
//! `Cmd::ToggleTool`). Spec: `docs/design/renderers.md`.

use egui::{Color32, CornerRadius, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

use super::fx::{self, Fx};
use super::icons::{Icon, paint_icon};
use super::paint::{Gradient, fade, gradient_rect_shape};
use super::style::Tokens;
use super::typography::{CODE, CODE_LINE, CONTROL, Ink, KICKER, META};
use crate::orbit::acp::{ToolCallKind, ToolCallStatus};
use crate::orbit::core::Cmd;
use crate::orbit::state::ToolCallRecord;

/// Mobile's `RADIUS_SM`.
pub const RADIUS: f32 = 8.0;

/// What a tool does (mobile's `ToolCategory`), from Deck's kind and the title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Read,
    Edit,
    Exec,
    Search,
    Web,
    Agent,
    Other,
}

/// A spawned agent (`Task`, `Agent`, mobile's "sub-agent" titles).
pub fn is_agent(title: &str) -> bool {
    let t = title.to_ascii_lowercase();
    t.starts_with("task") || t.starts_with("agent") || t.starts_with("sub-agent") || t.starts_with("subagent")
}

pub fn category(tc: &ToolCallRecord) -> Category {
    if spawns_agent(tc) { Category::Agent } else { kind_category(tc.kind, &tc.title) }
}

/// The call spawns a subagent: an agent title, or Claude Code's `Task`/`Agent` input (its
/// ACP title is the task's description, so only the input's `subagent_type` gives it away).
pub fn spawns_agent(tc: &ToolCallRecord) -> bool {
    is_agent(&tc.title) || tc.raw_input.contains("\"subagent_type\"")
}

/// What "Copy" takes from a call: the diff, else the output, else the input.
pub fn copy_text(tc: &ToolCallRecord) -> Option<String> {
    let pick = |s: &str| (!s.trim().is_empty()).then(|| s.to_owned());
    tc.diff_preview.as_deref().and_then(pick).or_else(|| pick(&tc.raw_output)).or_else(|| pick(&tc.raw_input))
}

/// [`category`] from a kind and title (permission requests have no record).
pub fn kind_category(kind: ToolCallKind, title: &str) -> Category {
    if is_agent(title) {
        return Category::Agent;
    }
    match kind {
        ToolCallKind::Read => Category::Read,
        ToolCallKind::Edit | ToolCallKind::Delete | ToolCallKind::Move => Category::Edit,
        ToolCallKind::Execute => Category::Exec,
        ToolCallKind::Search => Category::Search,
        ToolCallKind::Fetch => Category::Web,
        ToolCallKind::Think | ToolCallKind::Other => Category::Other,
    }
}

/// The category's tone and icon (mobile's `category_tone_and_icon`, tones from Acrux's theme).
pub fn tone(cat: Category, t: &Tokens) -> (Color32, Icon) {
    match cat {
        Category::Read => (t.info, Icon::File),
        Category::Edit => (t.warning, Icon::Pencil),
        Category::Exec => (t.success, Icon::Terminal),
        Category::Search => (t.purple, Icon::Search),
        Category::Web => (t.blue, Icon::Globe),
        Category::Agent => (t.ramp_ink[2], Icon::Spark),
        Category::Other => (t.muted, Icon::Wrench),
    }
}

/// Mobile's `status_label`.
pub fn status_label(status: ToolCallStatus) -> &'static str {
    match status {
        ToolCallStatus::Completed => "Done",
        ToolCallStatus::Failed => "Failed",
        ToolCallStatus::InProgress => "Running",
        ToolCallStatus::Pending => "Queued",
    }
}

/// The status colour role.
pub fn status_ink(status: ToolCallStatus) -> Ink {
    match status {
        ToolCallStatus::Completed => Ink::Success,
        ToolCallStatus::Failed => Ink::Danger,
        ToolCallStatus::InProgress | ToolCallStatus::Pending => Ink::Info,
    }
}

/// A rounded tone square with the icon in the tone (mobile's `.tool-icon`: tone at 18 %).
pub fn tone_icon(p: &egui::Painter, rect: Rect, icon: Icon, tone: Color32) {
    p.rect_filled(rect, (rect.width() * 0.28).round(), fade(tone, 0.18));
    paint_icon(p, icon, rect.center(), (rect.width() * 0.5).round(), tone);
}

/// What leads a [`chip`]'s label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lead {
    None,
    Check,
    Alert,
    /// `fx::dot_pulse` (running, listening).
    Pulse,
}

/// A pill with its right edge at `right`, centred on `cy` (mobile's tool status chip: tint,
/// 1 px border at 30 %, a leading mark, [`CONTROL`] label in the `ink`). Returns its rect.
#[allow(clippy::too_many_arguments)]
pub fn chip(ui: &Ui, right: f32, cy: f32, label: &str, ink: Ink, lead: Lead, t: &Tokens, fx: Fx) -> Rect {
    let fg = t.ink(ink);
    let g = CONTROL.galley(ui, label, fg);
    let lead_w = lead_width(lead);
    let h = 22.0;
    let w = 16.0 + lead_w + g.size().x;
    let rect = Rect::from_min_size(pos2(right - w, cy - h / 2.0), vec2(w, h));
    let p = ui.painter();
    p.rect(rect, h / 2.0, fade(fg, 0.14), Stroke::new(1.0, fade(fg, 0.30)), StrokeKind::Inside);
    let x = rect.left() + 8.0;
    match lead {
        Lead::Check => paint_icon(p, Icon::Check, pos2(x + 5.5, cy), 11.0, fg),
        Lead::Alert => paint_icon(p, Icon::Alert, pos2(x + 5.5, cy), 11.0, fg),
        Lead::Pulse => fx::dot_pulse(p, pos2(x + 3.5, cy), fg, fx),
        Lead::None => {}
    }
    p.galley(pos2(x + lead_w, cy - g.size().y / 2.0), g, fg);
    rect
}

fn lead_width(lead: Lead) -> f32 {
    match lead {
        Lead::Check | Lead::Alert => 15.0,
        Lead::Pulse => 12.0,
        Lead::None => 0.0,
    }
}

/// The width a [`chip`] takes.
pub fn chip_width(ui: &Ui, label: &str, lead: Lead) -> f32 {
    16.0 + lead_width(lead) + CONTROL.galley(ui, label, Color32::WHITE).size().x
}

/// A tool's status as a [`chip`] (Done, Failed, Running, Queued).
pub fn status_chip(ui: &Ui, right: f32, cy: f32, status: ToolCallStatus, t: &Tokens, fx: Fx) -> Rect {
    let lead = match status {
        ToolCallStatus::Completed => Lead::Check,
        ToolCallStatus::Failed => Lead::Alert,
        ToolCallStatus::InProgress => Lead::Pulse,
        ToolCallStatus::Pending => Lead::None,
    };
    chip(ui, right, cy, status_label(status), status_ink(status), lead, t, fx)
}

/// Lines of `text` coloured like a diff (`+` success, `-` danger, else `fallback`), at most
/// `max` lines, skipping the `---`/`+++` header.
pub fn diff_job(text: &str, max: usize, style: super::fonts::TextStyle, wrap: f32, t: &Tokens, fallback: Color32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap;
    let lines = text.lines().filter(|l| !l.starts_with("---") && !l.starts_with("+++")).take(max);
    for (i, line) in lines.enumerate() {
        let c = if line.starts_with('+') {
            t.ink(Ink::Success)
        } else if line.starts_with('-') {
            t.ink(Ink::Danger)
        } else {
            fallback
        };
        let sep = if i == 0 { "" } else { "\n" };
        job.append(&format!("{sep}{line}"), 0.0, style.format(c));
    }
    job
}

/// The header of a [`shell`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Face<'a> {
    pub category: Category,
    pub title: &'a str,
    pub location: Option<&'a str>,
    pub duration: &'a str,
    pub status: ToolCallStatus,
}

/// Mobile's `.tool-item`: glass, left tone wash and 3 px strip, a 44 px header with the tone
/// icon, the mono title (+ Deck's location), the duration and the status chip. `always` is
/// drawn under the header (a subagent's own calls); `body` (any widgets) only while `open`,
/// under a hairline. Returns whether the header was clicked.
#[allow(clippy::too_many_arguments)]
pub fn shell(
    ui: &mut Ui,
    face: Face<'_>,
    expandable: bool,
    open: bool,
    t: &Tokens,
    fx: Fx,
    always: impl FnOnce(&mut Ui),
    body: impl FnOnce(&mut Ui),
) -> bool {
    let (tone_c, icon) = tone(face.category, t);
    let mut clicked = false;
    let slot = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new().inner_margin(egui::Margin { left: 3, right: 1, top: 1, bottom: 1 }).show(ui, |ui| {
        ui.set_width(ui.available_width().max(60.0));
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let sense = if expandable { Sense::click() } else { Sense::hover() };
        let (head, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), sense);
        clicked = expandable && resp.clicked();
        if expandable && resp.hovered() {
            ui.painter().rect_filled(head, 0.0, t.hover);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let cy = head.center().y;
        let chip = status_chip(ui, head.right() - 8.0, cy, face.status, t, fx);
        let dur = META.galley(ui, face.duration, t.ink(Ink::Muted));
        let dur_x = chip.left() - 8.0 - dur.size().x;
        let p = ui.painter();
        p.galley(pos2(dur_x, cy - dur.size().y / 2.0), dur, t.ink(Ink::Muted));
        let icon_rect = Rect::from_min_size(pos2(head.left() + 8.0, cy - 14.0), vec2(28.0, 28.0));
        tone_icon(p, icon_rect, icon, tone_c);
        let left = icon_rect.right() + 8.0;
        let right = (dur_x - 10.0).max(left + 12.0);
        let mut job = CODE_LINE.job(face.title, t.ink(Ink::Primary), right - left);
        if let Some(loc) = face.location {
            job.append(&format!("  {loc}"), 0.0, CODE_LINE.format(t.ink(Ink::Muted)));
        }
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let g = ui.fonts_mut(|f| f.layout_job(job));
        ui.painter().galley(pos2(left, cy - g.size().y / 2.0), g, t.text);
        always(ui);
        if open && expandable {
            ui.painter().hline(head.x_range(), ui.cursor().top(), Stroke::new(1.0, t.fx.border));
            egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 12, top: 8, bottom: 12 }).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 8.0;
                body(ui);
            });
        }
    });
    let rect = inner.response.rect;
    let r = CornerRadius::same(RADIUS as u8);
    let wash = Gradient::new(90.0, &[(0.0, fade(tone_c, 0.12)), (0.60, Color32::TRANSPARENT), (1.0, Color32::TRANSPARENT)]);
    let strip = Rect::from_min_max(rect.min, pos2(rect.left() + 3.0, rect.bottom()));
    ui.painter().set(
        slot,
        Shape::Vec(vec![
            Shape::rect_filled(rect, r, t.fx.glass),
            gradient_rect_shape(ui.painter(), rect, RADIUS, &wash),
            Shape::rect_stroke(rect, r, Stroke::new(1.0, t.fx.border), StrokeKind::Inside),
            Shape::rect_filled(strip, CornerRadius { nw: RADIUS as u8, sw: RADIUS as u8, ne: 0, se: 0 }, tone_c),
        ]),
    );
    clicked
}

/// A [`shell`] for one of Deck's tool calls; the body is its DIFF / INPUT / OUTPUT blocks.
/// Returns the command for a click.
pub fn card(ui: &mut Ui, tc: &ToolCallRecord, t: &Tokens, fx: Fx) -> Option<Cmd> {
    let cat = category(tc);
    let (tone_c, _) = tone(cat, t);
    let has_details = tc.diff_preview.is_some() || !tc.raw_input.trim().is_empty() || !tc.raw_output.trim().is_empty();
    let duration = tc.duration_label();
    let face = Face {
        category: cat,
        title: if tc.title.is_empty() { "Tool call" } else { &tc.title },
        location: tc.locations.first().map(String::as_str),
        duration: &duration,
        status: tc.status,
    };
    let clicked = shell(ui, face, has_details, tc.expanded, t, fx, |_| {}, |ui| {
        let w = ui.available_width() - 24.0;
        if let Some(diff) = &tc.diff_preview {
            block(ui, "DIFF", tone_c, diff_job(diff, 60, CODE, w, t, t.ink(Ink::Secondary)), t);
        }
        for (name, value) in [("INPUT", &tc.raw_input), ("OUTPUT", &tc.raw_output)] {
            if !value.trim().is_empty() {
                let shown: String = value.lines().take(40).collect::<Vec<_>>().join("\n");
                block(ui, name, tone_c, CODE.job(&shown, t.ink(Ink::Secondary), w), t);
            }
        }
    });
    clicked.then(|| Cmd::ToggleTool(tc.id.clone()))
}

/// A labelled code block (mobile `.tool-body`: KICKER label in the tone, `.tool-pre` box).
pub fn block(ui: &mut Ui, label: &str, tone: Color32, job: egui::text::LayoutJob, t: &Tokens) {
    ui.vertical(|ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        let lg = KICKER.galley(ui, label, tone);
        let (lr, _) = ui.allocate_exact_size(lg.size(), Sense::hover());
        ui.painter().galley(lr.min, lg, tone);
        egui::Frame::new()
            .fill(t.code)
            .stroke(Stroke::new(1.0, t.fx.border))
            .corner_radius(CornerRadius::same(RADIUS as u8))
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let g = ui.fonts_mut(|f| f.layout_job(job));
                let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                ui.painter().galley(r.min, g, t.text2);
            });
    });
}
