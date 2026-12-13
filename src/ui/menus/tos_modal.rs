//! Terms of Service consent modal and one-time Auto mode safety warning modal.
//!
//! Ported 1:1 from Orbit mobile (`agy-pocket/android-egui/src/settings_ui/tos_modal.rs`).

use egui::{Context, Id, Rect, Sense, Stroke, Ui, UiBuilder, vec2};

use crate::orbit::core::Cmd;
use crate::orbit::state::{PickerKind, PickerOption};
use crate::ui::Acrux;
use crate::ui::fx::{self, Env, Floating};
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::menus::settings::kit;
use crate::ui::paint::fade;
use crate::ui::style::Tokens;
use crate::ui::tool::{Category, tone};
use crate::ui::tos::{
    AI_WARNING_BODY, AI_WARNING_TITLE, AUTO_MODE_POINTS, AUTO_MODE_SUBTITLE, AUTO_MODE_TITLE,
    AUTO_MODE_TOS_KEY, TosAction, TosSubject,
};
use crate::ui::typography::{CONTROL, META};
use crate::ui::widgets::Btn;

const MODAL_W: f32 = 380.0;
const MODAL_PAD: f32 = 16.0;

#[derive(Debug, Clone)]
pub struct PendingTos {
    pub subject: TosSubject,
    pub action: TosAction,
    pub agreed: bool,
}

#[derive(Debug, Clone)]
pub struct PendingAutoMode {
    pub choice: PickerOption,
    pub agreed: bool,
}

/// Opens the TOS consent modal for `subject`, or returns `Some(action)` immediately if already
/// accepted and not `ReviewOnly`.
pub fn request_tos_or_run(
    acrux: &mut Acrux,
    subject: TosSubject,
    action: TosAction,
) -> Option<TosAction> {
    let already = acrux.prefs.has_accepted_tos(subject.key());
    if already && action != TosAction::ReviewOnly {
        return Some(action);
    }
    acrux.menus.tos_modal = Some(PendingTos {
        subject,
        action,
        agreed: already,
    });
    None
}

/// Opens the one-time Auto mode safety warning modal if not yet accepted; returns `true` if
/// already accepted so the caller can switch immediately.
pub fn request_auto_mode(acrux: &mut Acrux, choice: PickerOption) -> bool {
    if acrux.prefs.has_accepted_tos(AUTO_MODE_TOS_KEY) {
        return true;
    }
    acrux.menus.auto_mode_prompt = Some(PendingAutoMode {
        choice,
        agreed: false,
    });
    false
}

/// Draws the Terms of Service consent modal when open. Returns `Some(action)` when the user
/// confirms and agrees.
pub fn show_tos_modal(ctx: &Context, acrux: &mut Acrux, env: &Env<'_>) -> Option<TosAction> {
    let mut pending = acrux.menus.tos_modal.clone()?;
    let subject = pending.subject;
    let t = acrux.tokens.clone();
    let screen = ctx.content_rect();
    let width = (screen.width() - 28.0).min(MODAL_W);
    let h_mem = Id::unique("acrux-tos-modal-height");
    let prev_h: Option<f32> = ctx.data(|d| d.get_temp(h_mem));
    let mut cancel = false;
    let mut confirm = false;
    let review_only = pending.action == TosAction::ReviewOnly;

    let modal = egui::Modal::new(Id::unique("acrux-tos-consent-modal"))
        .backdrop_color(t.fx.scrim)
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            ui.set_width(width);
            let top_left = ui.cursor().min;
            if let Some(h) = prev_h {
                let rect = Rect::from_min_size(top_left, vec2(width, h));
                fx::floating(ui.painter(), rect, Floating::WorkspacePopover, env);
            }
            let inner = Rect::from_min_size(
                top_left + vec2(MODAL_PAD, MODAL_PAD),
                vec2(width - MODAL_PAD * 2.0, 10_000.0),
            );
            let body = ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
                ui.set_width(inner.width());
                ui.spacing_mut().item_spacing = vec2(8.0, 10.0);

                let sub = format!("Terms of Service & AI notice · {}", subject.vendor());
                kit::section_head(ui, tone(Category::Edit, &t).0, Icon::Shield, subject.title(), &sub, &t);

                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    for point in subject.summary_points() {
                        kit::hint(ui, &format!("• {point}"), &t);
                    }
                });

                if let Some(url) = subject.tos_url() {
                    kit::row(ui, |ui| {
                        if kit::button(ui, Btn::Secondary, None, subject.tos_label(), true, &t) {
                            ctx.open_url(egui::OpenUrl::new_tab(url));
                        }
                    });
                }

                ai_warning_box(ui, &t);

                if !review_only {
                    kit::checkbox(
                        ui,
                        &mut pending.agreed,
                        "I agree to the provider's Terms of Service and understand that AI responses may be inaccurate.",
                        &t,
                    );
                }

                kit::row(ui, |ui| {
                    if review_only {
                        if kit::button(ui, Btn::Primary, None, "Close", true, &t) {
                            cancel = true;
                        }
                    } else {
                        if kit::button(ui, Btn::Ghost, None, "Cancel", true, &t) {
                            cancel = true;
                        }
                        if kit::button(ui, Btn::Primary, None, "Agree & continue", pending.agreed, &t) {
                            confirm = true;
                        }
                    }
                });
            });
            let total_h = body.response.rect.height() + MODAL_PAD * 2.0;
            ctx.data_mut(|d| d.insert_temp(h_mem, total_h));
            ui.allocate_exact_size(vec2(width, total_h), Sense::hover());
        });

    if cancel || modal.should_close() {
        acrux.menus.tos_modal = None;
        None
    } else if confirm {
        acrux.menus.tos_modal = None;
        acrux.prefs.accept_tos(subject.key());
        if acrux.demo.is_none() {
            acrux.prefs.save();
        }
        Some(pending.action)
    } else {
        acrux.menus.tos_modal = Some(pending);
        None
    }
}

/// One-time safety warning modal shown the first time the user switches into `auto` mode.
pub fn show_auto_mode_modal(ctx: &Context, acrux: &mut Acrux, env: &Env<'_>) {
    let Some(mut pending) = acrux.menus.auto_mode_prompt.clone() else {
        return;
    };
    let t = acrux.tokens.clone();
    let screen = ctx.content_rect();
    let width = (screen.width() - 28.0).min(MODAL_W);
    let h_mem = Id::unique("acrux-auto-mode-modal-height");
    let prev_h: Option<f32> = ctx.data(|d| d.get_temp(h_mem));
    let mut cancel = false;
    let mut confirm = false;

    let modal = egui::Modal::new(Id::unique("acrux-auto-mode-safety-modal"))
        .backdrop_color(t.fx.scrim)
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            ui.set_width(width);
            let top_left = ui.cursor().min;
            if let Some(h) = prev_h {
                let rect = Rect::from_min_size(top_left, vec2(width, h));
                fx::floating(ui.painter(), rect, Floating::WorkspacePopover, env);
            }
            let inner = Rect::from_min_size(
                top_left + vec2(MODAL_PAD, MODAL_PAD),
                vec2(width - MODAL_PAD * 2.0, 10_000.0),
            );
            let body = ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
                ui.set_width(inner.width());
                ui.spacing_mut().item_spacing = vec2(8.0, 10.0);

                kit::section_head(
                    ui,
                    tone(Category::Exec, &t).0,
                    Icon::Alert,
                    AUTO_MODE_TITLE,
                    AUTO_MODE_SUBTITLE,
                    &t,
                );

                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    for point in AUTO_MODE_POINTS {
                        kit::hint(ui, &format!("• {point}"), &t);
                    }
                });

                ai_warning_box(ui, &t);

                kit::checkbox(
                    ui,
                    &mut pending.agreed,
                    "I understand that Auto mode runs tools and commands without confirmation.",
                    &t,
                );

                kit::row(ui, |ui| {
                    if kit::button(ui, Btn::Ghost, None, "Cancel", true, &t) {
                        cancel = true;
                    }
                    if kit::button(ui, Btn::Primary, None, "Enable auto mode", pending.agreed, &t) {
                        confirm = true;
                    }
                });
            });
            let total_h = body.response.rect.height() + MODAL_PAD * 2.0;
            ctx.data_mut(|d| d.insert_temp(h_mem, total_h));
            ui.allocate_exact_size(vec2(width, total_h), Sense::hover());
        });

    if cancel || modal.should_close() {
        acrux.menus.auto_mode_prompt = None;
    } else if confirm {
        acrux.menus.auto_mode_prompt = None;
        acrux.prefs.accept_tos(AUTO_MODE_TOS_KEY);
        if acrux.demo.is_none() {
            acrux.prefs.save();
        }
        acrux.send(Cmd::Pick(PickerKind::Mode, pending.choice));
    } else {
        acrux.menus.auto_mode_prompt = Some(pending);
    }
}

/// Highlighted AI accuracy & safety warning box (1:1 from mobile `tos_modal.rs`).
fn ai_warning_box(ui: &mut Ui, t: &Tokens) {
    let warn_w = ui.available_width();
    egui::Frame::NONE
        .fill(fade(t.warning, 0.10))
        .stroke(Stroke::new(1.0, fade(t.warning, 0.45)))
        .corner_radius(t.surface.card_radius)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.set_width((warn_w - 20.0).max(80.0));
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                paint_icon(ui.painter(), Icon::Alert, ir.center(), 15.0, t.warning);
                let tg = CONTROL.galley(ui, AI_WARNING_TITLE, t.warning);
                let (tr, _) = ui.allocate_exact_size(tg.size(), Sense::hover());
                ui.painter().galley(tr.min, tg, t.warning);
            });
            let g = META.galley_wrapped(ui, AI_WARNING_BODY, t.text2, ui.available_width());
            let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
            ui.painter().galley(r.min, g, t.text2);
        });
}
