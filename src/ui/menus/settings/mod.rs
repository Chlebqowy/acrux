//! The Settings window: Orbit mobile's sheet (`android-egui/src/settings_ui.rs`: scrim,
//! `.modal-sheet`, sticky header, "Cancel / Save settings") laid out for the desktop, with the
//! tabs in a side rail. Mobile's tabs (Accounts, Bridges, Editor, Look, Sync, About) plus the
//! desktop's General, Agents and Keys.
//!
//! General and Look apply at once. Everything else is a draft ([`form::Form`]) written by "Save
//! settings"; buttons that act ([`Ask`]) run on what is shown, saving it first where they need
//! it. What Acrux can't do (yet) carries a "wip" tag ([`kit::wip`]).

mod about;
mod actions;
mod agents;
mod bridges;
mod form;
mod general;
mod kit;
mod look;
mod sync;

use egui::emath::TSTransform;
use egui::{Context, Id, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};

use crate::ui::fx::{self, Env, Floating, Motion};
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::paint::text_left;
use crate::ui::style::{S2, S3, S4, Tokens};
use crate::ui::typography::{CONTROL, NUMBER};
use crate::ui::widgets::{Btn, hairline};
use crate::ui::{Acrux, Overlay};
use crate::orbit::state::AppState;
use form::Form;
pub(crate) use actions::Ask;
pub use actions::Report;

const WIDTH: f32 = 760.0;
const HEIGHT: f32 = 640.0;
const HEADER_H: f32 = 56.0;
const FOOTER_H: f32 = 54.0;
const RAIL_W: f32 = 160.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    Accounts,
    Agents,
    Bridges,
    Editor,
    #[default]
    General,
    Keys,
    Look,
    Sync,
    About,
}

impl SettingsTab {
    pub const ALL: [SettingsTab; 9] = [
        Self::Accounts,
        Self::Agents,
        Self::Bridges,
        Self::Editor,
        Self::General,
        Self::Keys,
        Self::Look,
        Self::Sync,
        Self::About,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Look => "Look",
            Self::Agents => "Agents",
            Self::Accounts => "Accounts",
            Self::Bridges => "Bridges",
            Self::Editor => "Editor",
            Self::Sync => "Sync",
            Self::Keys => "Keys",
            Self::About => "About",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::General => Icon::Settings,
            Self::Look => Icon::Palette,
            Self::Agents => Icon::Spark,
            Self::Accounts => Icon::Shield,
            Self::Bridges => Icon::Orbit,
            Self::Editor => Icon::Code,
            Self::Sync => Icon::Branch,
            Self::Keys => Icon::Slash,
            Self::About => Icon::Alert,
        }
    }
}

/// What the window remembers between frames.
#[derive(Debug, Default)]
pub struct SettingsState {
    /// The form being edited (while open).
    draft: Option<Form>,
    /// Why the form can't be saved, or what is wrong on the Bridges tab.
    error: String,
    /// The last sync's output, filled by a background thread.
    report: actions::Report,
}

/// Draws the window while `acrux.overlay` is [`Overlay::Settings`] (and while it leaves).
/// `state` is the focused agent tab's, if it is one.
pub fn show(ctx: &Context, acrux: &mut Acrux, state: Option<&AppState>, env: &Env<'_>) {
    let open = acrux.overlay == Overlay::Settings;
    let scrim = fx::presence(ctx, Id::unique("acrux-settings-scrim"), open, Motion::Scrim);
    let p = fx::presence(ctx, Id::unique("acrux-settings-sheet"), open, Motion::Sheet);
    if !p.mounted {
        acrux.menus.form.draft = None;
        acrux.menus.form.error.clear();
        return;
    }
    let mut draft = match acrux.menus.form.draft.take() {
        Some(draft) => draft,
        None => actions::draft(acrux, state),
    };
    let report = actions::read(&acrux.menus.form.report);
    let t = acrux.tokens.clone();
    let screen = ctx.content_rect();
    let scrim_alpha = if p.exiting { p.opacity } else { scrim.opacity };
    let dim = egui::Area::new(Id::unique("acrux-settings-dim"))
        .order(egui::Order::Middle)
        .fade_in(false)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(r, 0.0, t.fx.scrim.gamma_multiply(scrim_alpha));
            resp
        });
    let mut close = open && dim.inner.clicked();
    let mut save = false;
    let mut asked = None;

    let w = (screen.width() - 24.0).min(WIDTH);
    let h = (screen.height() * 0.9).min(HEIGHT);
    let rect = Rect::from_min_size(pos2(screen.center().x - w / 2.0, screen.center().y - h / 2.0).round(), vec2(w, h));
    let area_id = Id::unique("acrux-settings-area");
    egui::Area::new(area_id)
        .order(egui::Order::Foreground)
        .fade_in(false)
        .fixed_pos(rect.min)
        .constrain(false)
        .show(ctx, |ui| {
            ctx.set_transform_layer(ui.layer_id(), p.transform(screen));
            ui.set_opacity(if p.exiting { p.opacity } else { p.opacity * scrim.opacity });
            if p.exiting {
                ui.disable();
            }
            ui.set_clip_rect(rect.expand(60.0));
            // The area must cover the sheet, or egui drops the wheel over it.
            ui.expand_to_include_rect(rect);
            ui.interact(rect, area_id.with("swallow"), Sense::click());
            fx::floating(ui.painter(), rect, Floating::ModalSheet, env);
            let header = Rect::from_min_size(rect.min, vec2(w, HEADER_H));
            fx::sheet_header(ui.painter(), header, env);
            close |= title_bar(ui, header, &t);

            let rail = Rect::from_min_max(pos2(rect.left(), header.bottom()), pos2(rect.left() + RAIL_W, rect.bottom()));
            tabs(ui, rail, &mut acrux.menus.tab, &t);
            let tab = acrux.menus.tab;

            let footer = Rect::from_min_max(pos2(rail.right(), rect.bottom() - FOOTER_H), rect.max);
            let body = Rect::from_min_max(pos2(rail.right() + S4, header.bottom()), pos2(rect.right() - S2, footer.top()));
            let mut body_ui = ui.new_child(UiBuilder::new().max_rect(body).id_salt("acrux-settings-body"));
            body_ui.set_clip_rect(body.intersect(ui.clip_rect()));
            egui::ScrollArea::vertical()
                .id_salt(("acrux-settings-scroll", tab.label()))
                .auto_shrink([false, false])
                .show(&mut body_ui, |ui| {
                    ui.set_width(body.width() - S3);
                    ui.spacing_mut().item_spacing = vec2(S2, S2);
                    ui.add_space(S3);
                    match tab {
                        SettingsTab::General => general::general(ui, acrux, &t),
                        SettingsTab::Look => look::show(ui, acrux, &mut draft, &t),
                        SettingsTab::Agents => agents::defaults(ui, &mut draft, &t),
                        SettingsTab::Accounts => asked = agents::accounts(ui, state, &t),
                        SettingsTab::Bridges => {
                            asked = bridges::show(ui, &mut draft, state, &mut acrux.menus.form.error, &t);
                        }
                        SettingsTab::Editor => agents::editor(ui, &mut draft, &t),
                        SettingsTab::Sync => asked = sync::show(ui, &mut draft, &report, &t),
                        SettingsTab::Keys => general::keys(ui, &t),
                        SettingsTab::About => asked = about::show(ui, state, &t),
                    }
                    ui.add_space(S4);
                });

            (save, close) = footer_bar(ui, footer, close, &acrux.menus.form.error, &t);
        });
    if !p.animating {
        ctx.set_transform_layer(egui::LayerId::new(egui::Order::Foreground, area_id), TSTransform::IDENTITY);
    }
    if open && let Some(ask) = asked {
        close |= actions::perform(ctx, acrux, &draft, ask);
    }
    if save && open {
        match draft.problem() {
            Some((tab, problem)) => {
                acrux.menus.form.error = problem.to_owned();
                acrux.menus.tab = tab;
            }
            None => close = actions::save(acrux, &draft),
        }
    }
    acrux.menus.form.draft = Some(draft);
    if close && open {
        acrux.menus.form.draft = None;
        acrux.menus.form.error.clear();
        super::close(acrux);
        ctx.request_repaint();
    }
}

/// The title and the close button. Returns "close".
fn title_bar(ui: &mut Ui, rect: Rect, t: &Tokens) -> bool {
    let title = NUMBER.galley(ui, "Settings", t.text);
    text_left(ui.painter(), title, rect.left() + S4, rect.center().y, t.text);
    let close = Rect::from_center_size(pos2(rect.right() - 28.0, rect.center().y), vec2(34.0, 34.0));
    crate::ui::widgets::icon_button(ui, close, "Close settings", Icon::Close, 17.0, true, t).clicked()
}

/// The tab rail: icon and name rows, the selected one filled.
fn tabs(ui: &mut Ui, rect: Rect, tab: &mut SettingsTab, t: &Tokens) {
    ui.painter().vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0, t.border));
    let inner = rect.shrink2(vec2(S2, S2));
    let step = (inner.height() / SettingsTab::ALL.len() as f32).min(34.0);
    for (i, each) in SettingsTab::ALL.into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(inner.left(), inner.top() + i as f32 * step), vec2(inner.width(), step - 2.0));
        let resp = ui.interact(r, Id::unique(("acrux-settings-tab", each.label())), Sense::click());
        let selected = *tab == each;
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, each.label()));
        let fg = kit::selection_surface(ui, r, &resp, selected, false, t);
        paint_icon(ui.painter(), each.icon(), pos2(r.left() + 18.0, r.center().y), 15.0, fg);
        text_left(ui.painter(), CONTROL.galley(ui, each.label(), fg), r.left() + 34.0, r.center().y, fg);
        if resp.clicked() {
            *tab = each;
        }
    }
}

/// `.modal-actions`: Cancel and Save, right-aligned under a rule. Returns (save, close).
fn footer_bar(ui: &mut Ui, rect: Rect, close: bool, error: &str, t: &Tokens) -> (bool, bool) {
    hairline(ui, rect.left()..=rect.right(), rect.top(), t);
    if !error.is_empty() {
        let width = (rect.width() - 280.0).max(80.0);
        let g = crate::ui::typography::TEXT.galley_ellipsized(ui, error, t.danger, width);
        text_left(ui.painter(), g, rect.left() + S4, rect.center().y, t.danger);
    }
    let row = rect.shrink2(vec2(S4, 0.0));
    let mut ui = ui.new_child(
        UiBuilder::new()
            .max_rect(row)
            .id_salt("acrux-settings-footer")
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    ui.spacing_mut().item_spacing.x = S2;
    let save = kit::button(&mut ui, Btn::Primary, None, "Save settings", true, t);
    let cancel = kit::button(&mut ui, Btn::Secondary, None, "Cancel", true, t);
    (save, close || cancel)
}
