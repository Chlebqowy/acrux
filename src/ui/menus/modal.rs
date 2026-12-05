//! Acrux's popup for errors and warnings, drawn like Orbit mobile's modals
//! (`android-egui/src/settings_ui/tos_modal.rs`: `tos_modal` / `auto_mode_modal`): an
//! `egui::Modal` over the scrim, the popover glass (`Floating::WorkspacePopover`), 380 pt wide,
//! padding 16, a section head with a tone tile, the text as hints, then Ghost buttons and the
//! Primary one.
//!
//! It is the app's [`ErrorView`]: input, severity filter and the report text come from the
//! framework's [`ErrorPopup`] (Esc / Enter dismiss, Shift+Esc dismisses all). Until Acrux is
//! built (the first frame) the framework's popup shows instead.

use egui::{Id, Rect, Sense, Ui, UiBuilder, vec2};

use super::settings::kit::{self, hint, pre, row, section_head};
use crate::error::popup::{ErrorPopup, ErrorView, PopupConfig, PopupResponse};
use crate::error::{Report, Severity};
use crate::theme::Theme;
use crate::ui::Shell;
use crate::ui::fx::{self, Env, Floating, Fx};
use crate::ui::icons::Icon;
use crate::ui::style::Tokens;
use crate::ui::widgets::{Btn, button_width, sm_button};

const MODAL_W: f32 = 380.0;
const MODAL_PAD: f32 = 16.0;

pub struct ErrorModal {
    shell: Shell,
    popup: ErrorPopup,
    /// Height of the last pass (the glass is painted before the content).
    last_h: Option<f32>,
}

impl ErrorModal {
    pub fn new(shell: Shell, config: PopupConfig) -> Self {
        Self { shell, popup: ErrorPopup::new(config), last_h: None }
    }
}

fn title(severity: Severity) -> &'static str {
    match severity {
        Severity::Info => "Info",
        Severity::Warning => "Warning",
        Severity::Error => "Error",
        Severity::Fatal => "Fatal error",
    }
}

fn tone(severity: Severity, t: &Tokens) -> egui::Color32 {
    match severity {
        Severity::Info => t.info,
        Severity::Warning => t.warning,
        Severity::Error | Severity::Fatal => t.danger,
    }
}

/// Mobile's `btn(.., Size::Sm, ..)`: 36 tall, padding 12.
fn btn(ui: &mut Ui, kind: Btn, label: &str, t: &Tokens) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(button_width(ui, None, label), 36.0), Sense::hover());
    sm_button(ui, rect, kind, None, label, true, t).clicked()
}

impl ErrorView for ErrorModal {
    fn min_severity(&self) -> Option<Severity> {
        self.popup.min_severity()
    }

    fn is_modal(&self) -> bool {
        self.popup.is_modal()
    }

    fn handle_input(&mut self, input: &mut egui::InputState, reports: &[&Report]) -> PopupResponse {
        self.popup.handle_input(input, reports)
    }

    fn show(&mut self, ui: &mut Ui, area: Rect, reports: &[&Report], theme: &Theme) -> PopupResponse {
        let Some(&newest) = reports.first() else {
            self.last_h = None;
            return PopupResponse::Ignored;
        };
        let mut look = None;
        self.shell.with_loaded(|acrux| look = Some((acrux.tokens.clone(), acrux.frost)));
        let Some((t, frost)) = look else { return self.popup.show(ui, area, reports, theme) };
        let ctx = ui.ctx().clone();
        let env = Env { t: &t.fx, frost, busy: false, launching: false, fx: Fx::of(&ctx) };
        let width = (area.width() - 28.0).min(MODAL_W);
        let prev_h = self.last_h;
        let error = &newest.error;
        let mut response = PopupResponse::Ignored;

        let modal = egui::Modal::new(Id::unique("acrux-error-modal"))
            .backdrop_color(t.fx.scrim)
            .frame(egui::Frame::NONE)
            .show(&ctx, |ui| {
                ui.set_width(width);
                let top_left = ui.cursor().min;
                if let Some(h) = prev_h {
                    fx::floating(ui.painter(), Rect::from_min_size(top_left, vec2(width, h)), Floating::WorkspacePopover, &env);
                }
                let inner = Rect::from_min_size(
                    top_left + vec2(MODAL_PAD, MODAL_PAD),
                    vec2(width - MODAL_PAD * 2.0, 10_000.0),
                );
                let body = ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
                    ui.set_width(inner.width());
                    ui.spacing_mut().item_spacing = vec2(8.0, 10.0);

                    let mut sub = self.popup.facts(newest);
                    if reports.len() > 1 {
                        sub.insert(0, format!("1 of {}", reports.len()));
                    }
                    section_head(ui, tone(error.severity, &t), Icon::Alert, title(error.severity), &sub.join(" · "), &t);

                    let room = (area.height() - 260.0).max(80.0);
                    egui::ScrollArea::vertical()
                        .id_salt("acrux-error-modal-body")
                        .max_height(room)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            kit::note(ui, &error.message, t.text);
                            if self.popup.config.show_causes {
                                for cause in &error.causes {
                                    hint(ui, &format!("• {cause}"), &t);
                                }
                            }
                            if let (true, Some(details)) = (self.popup.config.show_details, &error.details) {
                                ui.add_space(6.0);
                                pre(ui, details, &t);
                            }
                        });

                    row(ui, |ui| {
                        if btn(ui, Btn::Ghost, "Copy", &t) {
                            ui.ctx().copy_text(self.popup.text(newest));
                        }
                        if reports.len() > 1 && btn(ui, Btn::Ghost, &format!("Dismiss all ({})", reports.len()), &t) {
                            response = PopupResponse::DismissAll;
                        }
                        if btn(ui, Btn::Primary, "Dismiss", &t) {
                            response = PopupResponse::Dismiss;
                        }
                    });
                });
                let total_h = body.response.rect.height() + MODAL_PAD * 2.0;
                ui.allocate_exact_size(vec2(width, total_h), Sense::hover());
                total_h
            });
        if modal.should_close() && response == PopupResponse::Ignored {
            response = PopupResponse::Dismiss;
        }
        if prev_h.is_none_or(|h| (h - modal.inner).abs() > 0.5) {
            self.last_h = Some(modal.inner);
            ctx.request_discard("error modal: new height");
        }
        response
    }
}
