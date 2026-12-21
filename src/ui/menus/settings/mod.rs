//! The Settings window: Orbit mobile's sheet (`android-egui/src/settings_ui.rs`: scrim,
//! `.modal-sheet`, sticky header, "Cancel / Save settings") laid out for the desktop, with the
//! tabs in a side rail. Mobile's tabs (Accounts, Bridges, Editor, Look, Sync, About) plus the
//! desktop's General, Agents and Keys.
//!
//! General, Look and Conversation UI apply at once. Everything else is a draft ([`form::Form`]) written by "Save
//! settings"; buttons that act ([`Ask`]) run on what is shown, saving it first where they need
//! it.

mod about;
mod accounts;
mod actions;
mod agents;
mod bridges;
mod conversation_ui;
mod direct_api;
mod fonts_ui;
mod form;
mod general;
pub(crate) mod kit;
mod look;
mod search;
mod sync;
mod versions;
pub(crate) use versions::probe as cli_version;

use egui::emath::TSTransform;
use egui::{Context, Id, Key, Modifiers, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};

use crate::ui::fx::{self, Env, Floating, Motion};
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::paint::text_left;
use crate::ui::style::{S2, S3, S4, Tokens};
use crate::ui::typography::{CONTROL, NUMBER};
use crate::ui::widgets::{Btn, hairline};
use crate::ui::{Acrux, Overlay};
use crate::orbit::state::AppState;
use form::Form;
pub(crate) use actions::{Ask, execute_tos_action};
pub use accounts::sign_in;
pub use actions::{Report, join_remote_control, open_remote_control};

const WIDTH: f32 = 760.0;
const HEIGHT: f32 = 640.0;
const HEADER_H: f32 = 56.0;
const FOOTER_H: f32 = 54.0;
const RAIL_W: f32 = 160.0;
const STRIP_H: f32 = 36.0;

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
    ConversationUi,
    Sync,
    About,
}

impl SettingsTab {
    pub const ALL: [SettingsTab; 10] = [
        Self::Accounts,
        Self::Agents,
        Self::Bridges,
        Self::Editor,
        Self::General,
        Self::Keys,
        Self::Look,
        Self::ConversationUi,
        Self::Sync,
        Self::About,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Look => "Look",
            Self::ConversationUi => "Conversation UI",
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
            Self::ConversationUi => Icon::Chat,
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
    /// A closing draft is only for painting the exit animation.
    closing: bool,
    codex_models: Option<tokio::sync::watch::Receiver<Vec<String>>>,
    /// A pairing request this computer sent, waiting on both people.
    joining: Option<bridges::Joining>,
    /// Why the form can't be saved, or what is wrong on the Bridges tab.
    error: String,
    /// The search field's text; while set, the page lists matches.
    query: String,
    /// The last sync's output, filled by a background thread.
    report: actions::Report,
    /// Sign-ins and installs, which keep running while the window is closed.
    accounts: accounts::Accounts,
}

/// Draws the window while `acrux.overlay` is [`Overlay::Settings`] (and while it leaves).
/// `state` is the focused agent tab's, if it is one.
pub fn show(ctx: &Context, acrux: &mut Acrux, state: Option<&AppState>, env: &Env<'_>) {
    accounts::poll(acrux);
    let open = acrux.overlay == Overlay::Settings;
    let scrim = fx::presence(ctx, Id::unique("acrux-settings-scrim"), open, Motion::Scrim);
    let p = fx::presence(ctx, Id::unique("acrux-settings-sheet"), open, Motion::Sheet);
    if !p.mounted || (open && acrux.menus.form.closing) {
        acrux.menus.form.closing = false;
        acrux.menus.form.query.clear();
        acrux.menus.form.draft = None;
        acrux.menus.form.joining = None;
        acrux.menus.form.error.clear();
    }
    if !p.mounted {
        return;
    }
    let mut draft = match acrux.menus.form.draft.take() {
        Some(draft) => draft,
        None => {
            // Opening: the composer (or editor) gives up the keyboard.
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
            let (tx, rx) = tokio::sync::watch::channel(Vec::new());
            acrux.menus.form.codex_models = Some(rx);
            let repaint = ctx.clone();
            let bin = acrux.globals.bins.codex.clone();
            let cwd = state.filter(|s| !s.remote_peer && std::path::Path::new(&s.cwd).is_dir())
                .map_or_else(|| ".".into(), |s| s.cwd.clone());
            acrux.rt.spawn(async move {
                match crate::orbit::backend::codex_models(&bin, cwd.as_ref()).await {
                    Ok(models) => { tx.send_replace(models.into_iter().map(|m| m.id).collect()); }
                    Err(error) => eprintln!("Could not read Codex model catalog: {error}"),
                }
                repaint.request_repaint();
            });
            actions::draft(acrux, state)
        }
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

    let w = (screen.width() - 24.0).min(WIDTH).round();
    let h = (screen.height() * 0.9).min(HEIGHT).round();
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
            let compact = w < RAIL_W + 440.0 || h < HEADER_H + 2.0 * S2 + 34.0 * SettingsTab::ALL.len() as f32;
            let search_left = if compact { NUMBER.galley(ui, "Settings", t.text).size().x + S4 } else { RAIL_W };
            let field = Rect::from_min_max(
                pos2(header.left() + search_left + S4, header.center().y - 17.0),
                pos2(header.right() - 56.0, header.center().y + 17.0),
            );
            search::field(ui, field, &mut acrux.menus.form.query, &mut acrux.menus.tab, &t);

            let before = acrux.menus.tab;
            let (left, top) = if compact {
                let strip = Rect::from_min_size(pos2(rect.left(), header.bottom()), vec2(w, STRIP_H));
                tab_strip(ui, strip, &mut acrux.menus.tab, &t);
                (rect.left(), strip.bottom())
            } else {
                let rail = Rect::from_min_max(pos2(rect.left(), header.bottom()), pos2(rect.left() + RAIL_W, rect.bottom()));
                tabs(ui, rail, &mut acrux.menus.tab, &t);
                (rail.right(), header.bottom())
            };
            let tab = acrux.menus.tab;
            if tab != before {
                acrux.menus.form.query.clear();
            }
            let actions = tab != SettingsTab::ConversationUi;
            let inline = rect.bottom() - top < FOOTER_H + 140.0 || rect.right() - left < 360.0;
            let footer = Rect::from_min_max(pos2(left, rect.bottom() - FOOTER_H), rect.max);
            let body_bottom = if actions && !inline { footer.top() } else { rect.bottom() };
            let body = Rect::from_min_max(pos2(left + S4, top), pos2(rect.right() - S2, body_bottom));
            let mut body_ui = ui.new_child(UiBuilder::new().max_rect(body).id_salt("acrux-settings-body"));
            body_ui.set_clip_rect(body.intersect(ui.clip_rect()));
            egui::ScrollArea::vertical()
                .id_salt(("acrux-settings-scroll", tab.label()))
                .auto_shrink([false, false])
                .show(&mut body_ui, |ui| {
                    ui.set_width(body.width() - S3);
                    ui.spacing_mut().item_spacing = vec2(S2, S2);
                    ui.add_space(S3);
                    if !acrux.menus.form.query.trim().is_empty() {
                        search::results(ui, &mut acrux.menus.form.query, &mut acrux.menus.tab, &t);
                        return;
                    }
                    match tab {
                        SettingsTab::General => asked = general::general(ui, acrux, &t),
                        SettingsTab::Look => look::show(ui, acrux, &mut draft, &t),
                        SettingsTab::ConversationUi => conversation_ui::show(ui, acrux, &t),
                        SettingsTab::Agents => {
                            let catalog = acrux.menus.form.codex_models.as_ref().map(|rx| rx.borrow());
                            agents::defaults(ui, &mut draft, catalog.as_ref().map_or(&[], |v| v.as_slice()), &t);
                        },
                        SettingsTab::Accounts => asked = accounts::show(ui, &mut acrux.menus.form.accounts, state, &t),
                        SettingsTab::Bridges => {
                            let form = &mut acrux.menus.form;
                            asked = bridges::show(ui, &mut draft, state, &mut form.joining, &mut form.error, &t);
                        }
                        SettingsTab::Editor => agents::editor(ui, &mut draft, &t),
                        SettingsTab::Sync => asked = sync::show(ui, &mut draft, &report, &t),
                        SettingsTab::Keys => general::keys(ui, &mut draft.shortcuts, &t),
                        SettingsTab::About => asked = about::show(ui, acrux, state, &t),
                    }
                    if actions && inline {
                        let error = &acrux.menus.form.error;
                        if !error.is_empty() {
                            kit::hint(ui, error, &t);
                        }
                        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), FOOTER_H), Sense::hover());
                        (save, close) = footer_bar(ui, row, close, "", &t);
                    }
                    ui.add_space(S4);
                    let now = ui.memory(|m| m.focused());
                    let last = Id::unique("acrux-settings-focus");
                    if ui.data(|d| d.get_temp::<Option<Id>>(last)) != Some(now) {
                        ui.data_mut(|d| d.insert_temp(last, now));
                        let chosen = now.and_then(|id| ui.ctx().read_response(id));
                        if let Some(resp) = chosen.filter(|r| r.layer_id == ui.layer_id() && r.rect.x_range().intersects(body.x_range())) {
                            ui.scroll_to_rect(resp.rect, None);
                        }
                    }
                    if open {
                        scroll_keys(ui, body.height());
                    }
                });

            if actions && !inline {
                (save, close) = footer_bar(ui, footer, close, &acrux.menus.form.error, &t);
            }
            if open {
                focus_mark(ui, &t);
            }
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
            None => {
                match crate::ui::shortcuts::apply(&crate::ui::shortcuts::configured(ctx), &draft.shortcuts) {
                    Ok(_) => close = actions::save(acrux, &draft),
                    Err(error) => {
                        acrux.menus.form.error = error;
                        acrux.menus.tab = SettingsTab::Keys;
                    }
                }
            }
        }
    }
    acrux.menus.form.draft = Some(draft);
    acrux.menus.form.closing = !open || close;
    if close && open {
        super::close(acrux);
        ctx.request_repaint();
    }
}

/// ↑/↓ and PageUp/PageDown scroll the page, unless a text field has the keyboard. Tab and
/// Shift+Tab (egui's own) choose a control; Space or Enter uses it.
fn scroll_keys(ui: &mut Ui, page: f32) {
    let focused = ui.memory(|m| m.focused());
    if focused.is_some_and(|id| egui::TextEdit::load_state(ui.ctx(), id).is_some()) {
        return;
    }
    if let Some(id) = focused {
        // Arrows scroll; they don't walk the focus.
        let filter = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
    }
    let by = ui.input_mut(|i| {
        [(Key::ArrowUp, 48.0), (Key::ArrowDown, -48.0), (Key::PageUp, page), (Key::PageDown, -page)]
            .into_iter()
            .map(|(key, step)| step * i.count_and_consume_key(Modifiers::NONE, key) as f32)
            .sum::<f32>()
    });
    if by != 0.0 {
        ui.scroll_with_delta(vec2(0.0, by));
    }
}

/// Rings the control the keyboard is on (Acrux's painted controls don't draw their own).
fn focus_mark(ui: &mut Ui, t: &Tokens) {
    let Some(id) = ui.memory(|m| m.focused()) else { return };
    if let Some(resp) = ui.ctx().read_response(id) {
        crate::ui::widgets::focus_ring(ui, resp.rect.intersect(resp.interact_rect.expand(4.0)), t.surface.tile_radius(), t);
    }
}

/// The title and the close button. Returns "close".
fn title_bar(ui: &mut Ui, rect: Rect, t: &Tokens) -> bool {
    let title = NUMBER.galley(ui, "Settings", t.text);
    text_left(ui.painter(), title, rect.left() + S4, rect.center().y, t.text);
    let close = Rect::from_center_size(pos2(rect.right() - 28.0, rect.center().y), vec2(34.0, 34.0));
    crate::ui::widgets::icon_button(ui, close, "Close settings", Icon::Close, 17.0, true, t).clicked()
}

/// Orbit settings_ui.rs horizontal settings tabs. Follow a changed selection once so
/// the user can still scroll away from it to choose another page.
fn tab_strip(ui: &mut Ui, strip: Rect, tab: &mut SettingsTab, t: &Tokens) {
    let last = ui.scope_id().with("last-settings-tab");
    let reveal = ui.data_mut(|d| {
        let changed = d.get_temp::<SettingsTab>(last) != Some(*tab);
        d.insert_temp(last, *tab);
        changed
    });
    let mut child = ui.new_child(UiBuilder::new().max_rect(strip));
    child.set_clip_rect(strip.intersect(ui.clip_rect()));
    egui::ScrollArea::horizontal()
        .id_salt("settings-tabs")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .auto_shrink([false, true])
        .show(&mut child, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 0.0);
                ui.add_space(12.0);
                for each in SettingsTab::ALL {
                    let label = each.label();
                    let selected = *tab == each;
                    let width = 24.0 + CONTROL.galley(ui, label, t.text).size().x;
                    let (r, resp) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
                    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
                    let fg = kit::selection_surface(ui, r, &resp, selected, true, t);
                    text_left(ui.painter(), CONTROL.galley(ui, label, fg), r.left() + 12.0, r.center().y, fg);
                    if (selected && reveal || resp.has_focus()) && !ui.clip_rect().contains_rect(r) {
                        resp.scroll_to_me_animation(None, egui::style::ScrollAnimation::none());
                    }
                    if resp.clicked() {
                        *tab = each;
                    }
                }
                ui.add_space(12.0);
            });
        });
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
    } else if rect.width() >= 360.0 {
        let guide = "↑↓ or K J scroll · Tab / Shift+Tab choose · Space use · / search";
        let width = (rect.width() - 280.0).max(80.0);
        let g = crate::ui::typography::META.galley_ellipsized(ui, guide, t.muted, width);
        text_left(ui.painter(), g, rect.left() + S4, rect.center().y, t.muted);
    }
    let row = rect.shrink2(vec2(if rect.width() < 240.0 { S2 } else { S4 }, 0.0));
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
