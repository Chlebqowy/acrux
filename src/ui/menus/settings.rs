//! Orbit mobile's Settings sheet (`android-egui/src/settings_ui.rs` `settings_sheet`,
//! `sheet_header`, `settings_tab`, `peer_pill`, `checkbox_row`, copied): a sheet over a scrim
//! with a handle, a title, tabs and a scrolling body. Changes apply at once. Only the tabs for
//! what Acrux already has are here; mobile's Accounts, Bridges, Editor and Sync are not.

use egui::emath::TSTransform;
use egui::{Color32, Context, Id, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};

use super::super::fx::{self, Env, Floating, Motion};
use super::super::icons::{Icon, paint_icon};
use super::super::paint::gradient_rect;
use super::super::style::{S2, S3, S4, Tokens, alpha};
use super::super::typography::{CONTROL, LABEL, NUMBER, TEXT};
use super::super::{Acrux, Overlay};
use crate::orbit::config::ThemeMode;
use crate::orbit::state::AppState;

const HEADER_H: f32 = 121.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Look,
    General,
    About,
}

impl SettingsTab {
    pub const ALL: [SettingsTab; 3] = [Self::Look, Self::General, Self::About];

    pub fn label(self) -> &'static str {
        match self {
            Self::Look => "Look",
            Self::General => "General",
            Self::About => "About",
        }
    }
}

pub fn show(ctx: &Context, acrux: &mut Acrux, state: &AppState, env: &Env<'_>) {
    let open = acrux.overlay == Overlay::Settings;
    let scrim = fx::presence(ctx, Id::unique("acrux-settings-scrim"), open, Motion::Scrim);
    let p = fx::presence(ctx, Id::unique("acrux-settings-sheet"), open, Motion::Sheet);
    if !p.mounted {
        return;
    }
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

    // mobile's desktop `.modal-sheet`: 520 wide, 6dvh margins, as tall as its content
    let margin = screen.height() * 0.06;
    let w = (screen.width() - 24.0).min(520.0);
    let natural = HEADER_H + S3 + acrux.menus.sheet_h + S4;
    let h = natural.min(screen.height() - 2.0 * margin);
    let rect = Rect::from_min_size(pos2(screen.center().x - w / 2.0, screen.top() + margin), vec2(w, h));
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
            ui.interact(rect, area_id.with("swallow"), Sense::click());
            fx::floating(ui.painter(), rect, Floating::ModalSheet, env);
            let header = Rect::from_min_size(rect.min, vec2(w, HEADER_H));
            close |= sheet_header(ui, &mut acrux.menus.tab, header, env, &t);

            let body = Rect::from_min_max(pos2(rect.left() + S4, header.bottom()), pos2(rect.right() - S4, rect.bottom()));
            let mut body_ui = ui.new_child(UiBuilder::new().max_rect(body));
            body_ui.set_clip_rect(body);
            let tab = acrux.menus.tab;
            let out = egui::ScrollArea::vertical()
                .id_salt(("acrux-settings-body", tab.label()))
                .auto_shrink([false, false])
                .show(&mut body_ui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(S2, S2);
                    ui.add_space(S3);
                    let top = ui.cursor().top();
                    match tab {
                        SettingsTab::Look => look(ui, acrux, &t),
                        SettingsTab::General => general(ui, acrux, &t),
                        SettingsTab::About => about(ui, state, &t),
                    }
                    ui.cursor().top() - top
                });
            if (out.inner - acrux.menus.sheet_h).abs() > 0.5 {
                acrux.menus.sheet_h = out.inner;
                ctx.request_repaint();
            }
        });
    if !p.animating {
        ctx.set_transform_layer(egui::LayerId::new(egui::Order::Foreground, area_id), TSTransform::IDENTITY);
    }
    if close && open {
        super::close(acrux);
    }
}

/// `.modal-sheet-top`: handle, title, close button, tab strip. Returns "close".
fn sheet_header(ui: &mut Ui, tab: &mut SettingsTab, rect: Rect, env: &Env<'_>, t: &Tokens) -> bool {
    let painter = ui.painter().clone();
    fx::sheet_header(&painter, rect, env);
    painter.rect_filled(Rect::from_center_size(pos2(rect.center().x, rect.top() + 14.0), vec2(40.0, 4.0)), 2.0, t.border_strong);
    let head = Rect::from_min_size(pos2(rect.left() + 16.0, rect.top() + 24.0), vec2(rect.width() - 32.0, 44.0));
    let title = NUMBER.galley(ui, "Settings", t.text);
    painter.galley(pos2(head.left(), head.center().y - title.size().y / 2.0), title, t.text);
    let close = Rect::from_min_size(pos2(head.right() - 44.0, head.top()), vec2(44.0, 44.0));
    let resp = ui.interact(close, Id::unique("acrux-settings-close"), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close settings"));
    let hot = resp.hovered() || resp.is_pointer_button_down_on();
    if hot {
        painter.rect_filled(close, 8.0, t.hover);
    }
    paint_icon(&painter, Icon::Close, close.center(), 18.0, if hot { t.text } else { t.text2 });
    let closed = resp.clicked();

    // .settings-tabs: 32 tall pills, gap 4
    let mut x = rect.left() + 16.0;
    for each in SettingsTab::ALL {
        let width = 24.0 + CONTROL.galley(ui, each.label(), t.text).size().x;
        let r = Rect::from_min_size(pos2(x, rect.top() + 78.0), vec2(width, 32.0));
        if pill(ui, r, each.label(), *tab == each, t).clicked() {
            *tab = each;
        }
        x += width + 4.0;
    }
    closed
}

/// Mobile's `.settings-tab` / `peer_pill`: the fill gradient when selected, else outlined.
fn pill(ui: &Ui, rect: Rect, label: &str, selected: bool, t: &Tokens) -> Response {
    let resp = ui.interact(rect, Id::unique(("acrux-settings-pill", label)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    let p = ui.painter();
    let fg = if selected {
        fx::box_shadows(p, rect, 16.0, &[fx::BoxShadow::new(0.0, 2.0, 10.0, 0.0, alpha(t.fx.agent[1], 0.35))]);
        gradient_rect(p, rect, 16.0, &t.fill_grad());
        t.on_fill
    } else {
        let line = if resp.hovered() { t.border_strong } else { t.border };
        p.rect(rect, 16.0, alpha(t.text, 0.05), Stroke::new(1.0, line), StrokeKind::Inside);
        if resp.hovered() { t.text } else { t.text2 }
    };
    let g = CONTROL.galley(ui, label, fg);
    p.galley(rect.center() - g.size() / 2.0, g, fg);
    resp
}

fn label(ui: &mut Ui, text: &str, colour: Color32) {
    let g = LABEL.galley(ui, &text.to_uppercase(), colour);
    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter().galley(r.min, g, colour);
}

fn hint(ui: &mut Ui, text: &str, t: &Tokens) {
    let g = TEXT.galley_wrapped(ui, text, t.muted, ui.available_width());
    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter().galley(r.min, g, t.muted);
}

/// `.checkbox-row`: an 18 px box and its label. Returns whether it changed.
fn checkbox(ui: &mut Ui, checked: &mut bool, text: &str, t: &Tokens) -> bool {
    let w = ui.available_width();
    let g = TEXT.galley_wrapped(ui, text, t.text, w - 26.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, g.size().y.max(32.0)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *checked, text));
    let p = ui.painter();
    let b = Rect::from_min_size(pos2(rect.left(), rect.center().y - 9.0), vec2(18.0, 18.0));
    if *checked {
        p.rect_filled(b, 4.0, t.fill[0]);
        let tick = vec![
            pos2(b.left() + 4.0, b.center().y + 0.5),
            pos2(b.left() + 7.5, b.bottom() - 4.5),
            pos2(b.right() - 3.5, b.top() + 4.5),
        ];
        p.add(Shape::line(tick, Stroke::new(2.2, t.on_fill)));
    } else {
        let line = if resp.hovered() { t.accent } else { t.border_strong };
        p.rect(b, 4.0, alpha(t.text, 0.05), Stroke::new(1.5, line), StrokeKind::Inside);
    }
    p.galley(pos2(b.right() + 8.0, rect.center().y - g.size().y / 2.0), g, t.text);
    if resp.clicked() {
        *checked = !*checked;
    }
    resp.clicked()
}

fn look(ui: &mut Ui, acrux: &mut Acrux, t: &Tokens) {
    label(ui, "Color theme", t.text2);
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(S2, S2);
        for mode in ThemeMode::ALL {
            let width = 24.0 + CONTROL.galley(ui, mode.label(), t.text).size().x;
            let (r, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
            if pill(ui, r, mode.label(), acrux.theme.mode == mode, t).clicked() {
                picked = Some(mode);
            }
        }
    });
    if let Some(mode) = picked {
        acrux.set_theme(mode);
    }
    ui.add_space(S3);
    label(ui, "Agent colours", t.text2);
    if checkbox(ui, &mut acrux.prefs.per_agent_colors, "Colours follow the active agent", t) {
        acrux.apply_config();
    }
    hint(ui, "When off, every agent uses Acrux gold.", t);
}

fn general(ui: &mut Ui, acrux: &mut Acrux, t: &Tokens) {
    label(ui, "Window", t.text2);
    let prefs = &mut acrux.prefs;
    let mut changed = checkbox(ui, &mut prefs.show_sidebar, "Show the sidebar (Ctrl+B)", t);
    changed |= checkbox(ui, &mut prefs.show_inspector, "Show the inspector (Ctrl+I)", t);
    ui.add_space(S3);
    label(ui, "Startup", t.text2);
    changed |= checkbox(ui, &mut prefs.restore_tabs, "Reopen last time's tabs and sessions", t);
    if changed && acrux.demo.is_none() {
        acrux.prefs.save();
    }
}

fn about(ui: &mut Ui, s: &AppState, t: &Tokens) {
    label(ui, crate::APP_TITLE, t.text2);
    hint(ui, &format!("Version {}", env!("CARGO_PKG_VERSION")), t);
    ui.add_space(S3);
    label(ui, "Agents", t.text2);
    for kind in super::super::sidebar::AGENTS {
        let status = s.agent_registry.get(kind).map_or("Unknown", |a| a.availability.label());
        hint(ui, &format!("{}: {status}", kind.label()), t);
    }
}
