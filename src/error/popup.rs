//! The error popup: [`ErrorView`] (the trait; swap it with `App::with_error_view`),
//! [`ErrorPopup`] (the default) and its [`PopupConfig`].
//!
//! The popup is a layer inside the main window (an `egui::Area` in the foreground order),
//! never a separate window or viewport. While a modal view is shown, the app draws the layout
//! disabled (faded, no interaction), paints the `popup.backdrop` color over it and keeps
//! keyboard input away from components.

use std::time::Duration;

use egui::{
    Align, Area, CornerRadius, Event, Frame, Id, InputState, LayerId, Layout, Margin, Order, Rect,
    ScrollArea, Stroke, Ui, Vec2, vec2,
};
use serde::{Deserialize, Serialize};

use super::{AppError, Report, Severity};
use crate::action::Action;
use crate::keymap::KeySpec;
use crate::layout::{Anchor, Extent};
use crate::theme::{Palette, Theme, keys};

/// What the popup wants after handling input or drawing.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub enum PopupResponse {
    /// Nothing happened; for keys: the key goes on to the global bindings (never to
    /// components while the popup is modal).
    #[default]
    Ignored,
    /// Handled, nothing else to do.
    Consumed,
    /// Dismiss the newest report.
    Dismiss,
    /// Dismiss every shown report.
    DismissAll,
    /// Apply this action (e.g. a "Quit" button).
    Emit(Action),
}

/// Presents pending errors. `reports` is always newest first and only contains reports at or
/// above [`ErrorView::min_severity`].
pub trait ErrorView {
    /// Errors below this are logged but not shown; `None` shows nothing.
    fn min_severity(&self) -> Option<Severity> {
        Some(Severity::Warning)
    }

    /// Whether the rest of the UI is blocked while this is shown.
    fn is_modal(&self) -> bool {
        true
    }

    /// Sees the frame's input before anything else (consume what you handle).
    fn handle_input(&mut self, input: &mut InputState, reports: &[&Report]) -> PopupResponse {
        let _ = (input, reports);
        PopupResponse::Ignored
    }

    /// Draw over `area` (the whole window). Called every frame while `reports` isn't empty.
    fn show(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        reports: &[&Report],
        theme: &Theme,
    ) -> PopupResponse;
}

/// Settings of the default [`ErrorPopup`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PopupConfig {
    pub enabled: bool,
    /// Errors below this are logged but not shown.
    pub min_severity: Severity,
    pub width: Extent,
    /// Height of the scrollable body; `Auto` fits the content (up to the window).
    pub height: Extent,
    pub align: Anchor,
    /// Distance from the window edges in points.
    pub margin: f32,
    /// Block and fade the rest of the UI while shown.
    pub modal: bool,
    pub show_causes: bool,
    pub show_origin: bool,
    pub show_location: bool,
    pub show_kind: bool,
    /// Extra text such as backtraces.
    pub show_details: bool,
    /// Footer with buttons (dismiss, dismiss all, copy) and the key hint.
    pub show_footer: bool,
    pub dismiss_keys: Vec<KeySpec>,
    pub dismiss_all_keys: Vec<KeySpec>,
    /// Dismiss automatically after this many milliseconds (toast style).
    pub auto_dismiss_ms: Option<u64>,
}

impl Default for PopupConfig {
    fn default() -> Self {
        let key = |spec| KeySpec::parse(spec).expect("valid built-in key");
        Self {
            enabled: true,
            min_severity: Severity::Warning,
            width: Extent::Fit { min: 280.0, max: 560.0 },
            height: Extent::Auto,
            align: Anchor::Center,
            margin: 16.0,
            modal: true,
            show_causes: true,
            show_origin: true,
            show_location: true,
            show_kind: false,
            show_details: false,
            show_footer: true,
            dismiss_keys: vec![key("escape"), key("enter")],
            dismiss_all_keys: vec![key("shift+escape")],
            auto_dismiss_ms: None,
        }
    }
}

/// The default [`ErrorView`]: a box showing the newest error, with buttons.
#[derive(Debug, Clone, Default)]
pub struct ErrorPopup {
    pub config: PopupConfig,
    /// The report being shown and since when (for `auto_dismiss_ms`).
    current: Option<(AppError, f64)>,
    /// Size of the popup in the last pass: egui anchors an area by its previous size, so a
    /// new size triggers one more pass to place it correctly before it is shown.
    last_size: Option<Vec2>,
}

/// Theme suffix of a severity (`popup.<suffix>`, `popup.title.<suffix>`).
pub fn severity_suffix(severity: Severity) -> &'static str {
    match severity {
        Severity::Info => "info",
        Severity::Warning => "warning",
        Severity::Error => "error",
        Severity::Fatal => "fatal",
    }
}

fn severity_title(severity: Severity) -> &'static str {
    match severity {
        Severity::Info => "Info",
        Severity::Warning => "Warning",
        Severity::Error => "Error",
        Severity::Fatal => "Fatal error",
    }
}

impl ErrorPopup {
    pub fn new(config: PopupConfig) -> Self {
        Self { config, current: None, last_size: None }
    }

    /// The facts line: origin, location, kind and repeat count (as configured).
    pub fn facts(&self, report: &Report) -> Vec<String> {
        let error = &report.error;
        let mut facts = Vec::new();
        if let (true, Some(origin)) = (self.config.show_origin, error.origin) {
            facts.push(format!("in {origin}"));
        }
        if let (true, Some(location)) = (self.config.show_location, &error.location) {
            facts.push(format!("at {location}"));
        }
        if self.config.show_kind {
            facts.push(format!("{:?}", error.kind));
        }
        if report.count > 1 {
            facts.push(format!("×{}", report.count));
        }
        facts
    }

    /// Everything about a report as plain text (what the copy button copies).
    pub fn text(&self, report: &Report) -> String {
        let error = &report.error;
        let mut text = format!("{}: {}", severity_title(error.severity), error.message);
        for cause in &error.causes {
            text.push_str(&format!("\ncaused by: {cause}"));
        }
        let facts = self.facts(report);
        if !facts.is_empty() {
            text.push_str(&format!("\n{}", facts.join(" · ")));
        }
        if let Some(details) = &error.details {
            text.push_str(&format!("\n\n{details}"));
        }
        text
    }

    /// The scrollable body for one report.
    pub fn body(&self, ui: &mut Ui, report: &Report, theme: &Theme) {
        let error = &report.error;
        let detail = theme.get(keys::POPUP_DETAIL);
        ui.label(theme.get(keys::POPUP_MESSAGE).rich(error.message.as_str(), ui.style()));
        if self.config.show_causes && !error.causes.is_empty() {
            ui.add_space(6.0);
            ui.label(detail.rich("Caused by:", ui.style()));
            for (index, cause) in error.causes.iter().enumerate() {
                ui.label(format!("{}. {cause}", index + 1));
            }
        }
        let facts = self.facts(report);
        if !facts.is_empty() {
            ui.add_space(6.0);
            ui.label(detail.rich(facts.join(" · "), ui.style()));
        }
        if let (true, Some(details)) = (self.config.show_details, &error.details) {
            ui.add_space(6.0);
            ui.label(detail.monospace().rich(details.as_str(), ui.style()));
        }
    }

    /// Dismiss automatically once the newest report has been shown long enough.
    fn auto_dismiss(&mut self, ui: &Ui, newest: &Report) -> bool {
        let Some(ms) = self.config.auto_dismiss_ms else { return false };
        let now = ui.input(|input| input.time);
        let since = match &self.current {
            Some((error, since)) if error.same_as(&newest.error) => *since,
            _ => {
                self.current = Some((newest.error.clone(), now));
                now
            }
        };
        let deadline = since + ms as f64 / 1000.0;
        if now >= deadline {
            self.current = None;
            return true;
        }
        ui.ctx().request_repaint_after(Duration::from_secs_f64(deadline - now));
        false
    }
}

impl ErrorView for ErrorPopup {
    fn min_severity(&self) -> Option<Severity> {
        self.config.enabled.then_some(self.config.min_severity)
    }

    fn is_modal(&self) -> bool {
        self.config.modal
    }

    fn handle_input(&mut self, input: &mut InputState, _reports: &[&Report]) -> PopupResponse {
        let config = &self.config;
        let mut response = PopupResponse::Ignored;
        input.events.retain(|event| {
            let Event::Key { key, pressed: true, modifiers, .. } = event else { return true };
            let hit = |keys: &[KeySpec]| keys.iter().any(|spec| spec.matches(*key, *modifiers));
            if hit(&config.dismiss_all_keys) {
                response = PopupResponse::DismissAll;
            } else if hit(&config.dismiss_keys) {
                response = PopupResponse::Dismiss;
            } else {
                return true;
            }
            false
        });
        response
    }

    fn show(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        reports: &[&Report],
        theme: &Theme,
    ) -> PopupResponse {
        let Some(&newest) = reports.first() else {
            self.current = None;
            self.last_size = None;
            return PopupResponse::Ignored;
        };
        if self.auto_dismiss(ui, newest) {
            return PopupResponse::Dismiss;
        }
        let ctx = ui.ctx().clone();
        let id = Id::NULL.with("error popup");
        let visuals = ui.visuals().clone();
        if self.config.modal {
            let color = theme.get(keys::POPUP_BACKDROP).bg_or(&visuals, Palette::Transparent);
            let painter = ctx.layer_painter(LayerId::new(Order::Middle, id.with("backdrop")));
            painter.rect_filled(area, CornerRadius::ZERO, color);
        }

        let suffix = severity_suffix(newest.error.severity);
        let style = theme.patched(keys::POPUP, format!("popup.{suffix}"));
        let title = theme.patched(keys::POPUP_TITLE, format!("popup.title.{suffix}"));
        let margin = self.config.margin.max(0.0);
        let width = self.config.width.resolve(area.width() - 2.0 * margin, || None);
        let room = (area.height() - 2.0 * margin - 120.0).max(60.0);
        let body_height = self.config.height.resolve(room, || None);
        let (fx, fy) = self.config.align.factors();
        let offset = vec2(margin * (1.0 - 2.0 * fx), margin * (1.0 - 2.0 * fy));
        let frame = Frame::NONE
            .fill(style.bg_or(&visuals, Palette::Window))
            .stroke(Stroke::new(
                style.border_width.unwrap_or(1.0),
                style.border_or(&visuals, Palette::Error),
            ))
            .corner_radius(CornerRadius::same(style.radius.unwrap_or(0.0).clamp(0.0, 255.0) as u8))
            .inner_margin(Margin::same(12));

        let mut response = PopupResponse::Ignored;
        let shown = Area::new(id)
            .order(Order::Foreground)
            .anchor(self.config.align.align2(), offset)
            .movable(false)
            .constrain(true)
            .show(&ctx, |ui| {
                frame.show(ui, |ui| {
                    ui.set_width((width - 26.0).max(40.0));
                    ui.horizontal(|ui| {
                        ui.label(title.rich(severity_title(newest.error.severity), ui.style()));
                        if reports.len() > 1 {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.weak(format!("1/{}", reports.len()));
                            });
                        }
                    });
                    ui.add_space(4.0);
                    let auto = matches!(self.config.height, Extent::Auto | Extent::Fit { .. });
                    ScrollArea::vertical()
                        .max_height(body_height)
                        .auto_shrink([false, auto])
                        .show(ui, |ui| self.body(ui, newest, theme));
                    if self.config.show_footer {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui.button("Dismiss").clicked() {
                                response = PopupResponse::Dismiss;
                            }
                            if reports.len() > 1
                                && ui.button(format!("Dismiss all ({})", reports.len())).clicked()
                            {
                                response = PopupResponse::DismissAll;
                            }
                            if ui.button("Copy").clicked() {
                                ui.ctx().copy_text(self.text(newest));
                            }
                            if let Some(key) = self.config.dismiss_keys.first() {
                                ui.weak(format!("{key} to dismiss"));
                            }
                        });
                    }
                });
            });
        ctx.move_to_top(shown.response.layer_id);
        let size = shown.response.rect.size();
        if self.last_size.is_none_or(|last| (last - size).length() > 0.5) {
            self.last_size = Some(size);
            ctx.request_discard("error popup: new size");
        }
        response
    }
}
