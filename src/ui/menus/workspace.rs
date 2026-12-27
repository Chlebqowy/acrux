//! Orbit Android's Workspace folder picker, using Acrux's local filesystem browser.

use std::path::{Path, PathBuf};

use egui::emath::TSTransform;
use egui::{Align, Id, Key, Layout, Modifiers, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};

use super::settings::kit::{self, Input};
use crate::orbit::state::{PickerKind, PickerOption};
use crate::ui::file_manager::{CreateKind, FileManagerState};
use crate::ui::fx::{self, Env, Floating, Motion};
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::paint::{one_line, text_left};
use crate::ui::style::{S2, S3, Tokens};
use crate::ui::typography::{HEADING, ITEM, TEXT};
use crate::ui::widgets::{self, Btn, focus_ring};
use crate::ui::{Acrux, Overlay, Tab};

pub(crate) fn open(acrux: &mut Acrux) {
    if acrux.overlay == Overlay::Workspace {
        close(acrux);
        return;
    }
    let (link, cwd) = if let Some(git) = acrux.focused().and_then(Tab::git) {
        (git.remote.clone(), git.cwd.to_string_lossy().into_owned())
    } else {
        let Some(state) = acrux.active_state() else { return };
        let link = state.remote_peer.then(|| acrux.tab_link(&state));
        // A peer tab without a link lists the folders it knows.
        if matches!(link, Some(None)) {
            super::list_picker(acrux, PickerKind::Workspace);
            return;
        }
        (link.flatten(), state.cwd.clone())
    };
    let mut browser = if let Some(link) = link {
        FileManagerState::linked(link, &cwd, "")
    } else if acrux.demo.is_some() {
        FileManagerState::demo()
    } else {
        FileManagerState::new(Some(PathBuf::from(&cwd)))
    };
    if !browser.demo && browser.remote.is_none() && Path::new(&cwd) != browser.cwd.as_path() {
        browser.browse_str(&cwd);
    }
    crate::ui::commands::close_all(acrux);
    acrux.focus_composer = false;
    acrux.ctx.memory_mut(|m| {
        if let Some(id) = m.focused() {
            m.surrender_focus(id);
        }
    });
    acrux.menus.workspace = Some(browser);
    acrux.overlay = Overlay::Workspace;
    acrux.ctx.request_repaint();
}

fn close(acrux: &mut Acrux) {
    acrux.menus.workspace = None;
    super::close(acrux);
}

#[derive(Debug, Default, PartialEq, Eq)]
enum Intent {
    #[default]
    None,
    Close,
    Browse(String),
    Create(String),
    Use,
}

pub(super) fn show(ui: &Ui, acrux: &mut Acrux, recent: &[String], env: &Env<'_>) {
    let ctx = ui.ctx();
    let open = acrux.overlay == Overlay::Workspace;
    let p = fx::presence(ctx, Id::unique("acrux-workspace-presence"), open, Motion::Float);
    if !open {
        return;
    }
    let Some(mut browser) = acrux.menus.workspace.take() else { return };
    browser.poll();
    // Recent folders of the computer being browsed.
    let known = browser.remote.is_some().then(|| acrux.active_state().map(|s| s.folders()).unwrap_or_default());
    let recent = known.as_deref().unwrap_or(recent);
    let t = &acrux.tokens;
    let screen = ctx.content_rect();
    // Mobile's sheet (480 × 540 pt) fills a phone; on a desktop window it grows with the
    // window, up to a comfortable reading width.
    let width = (screen.width() * 0.6).clamp(480.0, 960.0).min(screen.width() - 2.0 * S3).max(1.0);
    let top = screen.top() + (screen.height() * 0.1).clamp(S2, 48.0);
    let height = (screen.height() * 0.8).clamp(520.0, 900.0).min(screen.bottom() - top - S3).max(1.0);
    let panel =
        Rect::from_min_size(pos2(screen.center().x - width / 2.0, top), vec2(width, height));
    let clicked_outside = egui::Area::new(Id::unique("acrux-workspace-scrim"))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, response) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(rect, 0.0, t.fx.scrim.gamma_multiply(p.opacity));
            response.clicked()
        })
        .inner;
    let escape = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
    if escape || clicked_outside {
        close(acrux);
        return;
    }
    let area_id = Id::unique("acrux-workspace");
    let intent = egui::Area::new(area_id)
        .order(egui::Order::Foreground)
        .fixed_pos(panel.min)
        .constrain(false)
        .fade_in(false)
        .show(ctx, |ui| {
            ctx.set_transform_layer(ui.layer_id(), p.transform(panel));
            ui.set_opacity(p.opacity);
            // The manually positioned child does not size its parent for wheel hit-testing.
            ui.set_min_size(panel.size());
            ui.interact(panel, Id::unique("acrux-workspace-hit"), Sense::click());
            fx::floating(ui.painter(), panel, Floating::WorkspacePopover, env);
            let mut child = ui.new_child(UiBuilder::new().max_rect(panel.shrink(14.0)));
            child.set_clip_rect(panel.intersect(ctx.content_rect()));
            child.spacing_mut().item_spacing = vec2(6.0, 6.0);
            draw(&mut child, &mut browser, recent, t)
        })
        .inner;
    if !p.animating {
        ctx.set_transform_layer(egui::LayerId::new(egui::Order::Foreground, area_id), TSTransform::IDENTITY);
    }
    match intent {
        Intent::Close => {
            close(acrux);
            return;
        }
        Intent::Browse(dir) => {
            browser.browse_str(&dir);
            browser.reveal = true;
        }
        Intent::Create(name) => match browser.create_item(CreateKind::Dir, &name) {
            Ok(_) => browser.dir_error.clear(),
            Err(error) => browser.dir_error = error,
        },
        Intent::Use => {
            let path = browser.path_input.trim().to_owned();
            if !path.is_empty() {
                // The other computer answers later: a typed path is listed first, then used.
                let listed = browser.remote.is_none() || path == browser.cwd.to_string_lossy();
                if !listed || browser.remote.is_none() {
                    browser.browse_str(&path);
                }
                if listed && !browser.loading() && browser.dir_error.is_empty() {
                    let path = browser.cwd.to_string_lossy().into_owned();
                    if let Some(git) = acrux.focused_mut().and_then(Tab::git_mut) {
                        git.assign(&path);
                        acrux.save_tabs();
                        close(acrux);
                        return;
                    }
                    let differs = acrux
                        .active_state()
                        .is_some_and(|s| Path::new(&s.cwd) != browser.cwd.as_path());
                    if differs {
                        let label = browser.cwd.file_name().map_or_else(
                            || path.clone(),
                            |name| name.to_string_lossy().into_owned(),
                        );
                        super::super::sidebar::select(
                            acrux,
                            PickerKind::Workspace,
                            PickerOption {
                                id: path,
                                label,
                                description: String::new(),
                                active: false,
                                ..Default::default()
                            },
                        );
                    }
                    close(acrux);
                    return;
                }
            }
        }
        Intent::None => {}
    }
    acrux.menus.workspace = Some(browser);
}

fn draw(ui: &mut Ui, browser: &mut FileManagerState, recent: &[String], t: &Tokens) -> Intent {
    let mut result = Intent::None;
    ui.horizontal(|ui| {
        let (icon, _) = ui.allocate_exact_size(vec2(18.0, 22.0), Sense::hover());
        paint_icon(ui.painter(), Icon::Folder, icon.center(), 15.0, t.fx.agent[0]);
        let heading = match &browser.remote {
            Some(link) => format!("Workspace folder on {}", link.name),
            None => "Workspace folder".to_owned(),
        };
        ui.label(HEADING.rich(heading).color(t.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
            if widgets::icon_button(ui, r, "Close workspace picker", Icon::Close, 15.0, true, t)
                .clicked()
            {
                result = Intent::Close;
            }
        });
    });
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 64.0).max(56.0);
        let path = kit::input_w(
            ui,
            width,
            "Workspace path",
            &mut browser.path_input,
            "~/projects",
            Input::Code,
            t,
        );
        let empty = browser.path_input.trim().is_empty();
        if kit::button(ui, Btn::Secondary, None, "Go", !empty, t) {
            result = Intent::Browse(browser.path_input.clone());
        } else if path.lost_focus()
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))
            && !empty
        {
            result = Intent::Use;
        }
    });
    ui.horizontal_wrapped(|ui| {
        if let Some(home) = &browser.home
            && kit::pill(ui, Some(Icon::Folder), "~ Home", false, t)
        {
            result = Intent::Browse(home.to_string_lossy().into_owned());
        }
        if let Some(parent) = &browser.parent
            && kit::pill(ui, None, ".. Up", false, t)
        {
            result = Intent::Browse(parent.to_string_lossy().into_owned());
        }
        for path in recent.iter().take(3) {
            let label = path.rsplit(['/', '\\']).find(|s| !s.is_empty()).unwrap_or(path);
            if kit::pill(ui, None, label, false, t) {
                result = Intent::Browse(path.clone());
            }
        }
        if browser.creating.is_none() && kit::pill(ui, Some(Icon::Plus), "Folder", false, t) {
            browser.creating = Some(CreateKind::Dir);
            browser.focus_new_name = true;
        }
    });
    if browser.creating.is_some() {
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 140.0).max(56.0);
            let name = kit::input_w(
                ui,
                width,
                "New folder name",
                &mut browser.new_name,
                "New folder name",
                Input::Code,
                t,
            );
            if std::mem::take(&mut browser.focus_new_name) {
                name.request_focus();
            }
            let enabled = !browser.new_name.trim().is_empty();
            let submitted =
                name.lost_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
            if (kit::button(ui, Btn::Primary, None, "Create", enabled, t) || submitted) && enabled {
                result = Intent::Create(browser.new_name.clone());
            }
            if kit::button(ui, Btn::Ghost, None, "Cancel", true, t) {
                browser.creating = None;
                browser.new_name.clear();
            }
        });
    }
    if !browser.dir_error.is_empty() {
        ui.label(egui::RichText::new(&browser.dir_error).font(TEXT.font_id()).color(t.danger));
    }

    let usable = (ui.available_height() - 42.0).max(0.0);
    let typing = ui
        .memory(|m| m.focused())
        .is_some_and(|id| egui::TextEdit::load_state(ui.ctx(), id).is_some());
    if !typing {
        let take = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if take(Key::ArrowDown) || take(Key::J) {
            browser.selected_idx =
                (browser.selected_idx + 1).min(browser.dirs.len().saturating_sub(1));
            browser.reveal = true;
        } else if take(Key::ArrowUp) || take(Key::K) {
            browser.selected_idx = browser.selected_idx.saturating_sub(1);
            browser.reveal = true;
        } else if take(Key::ArrowLeft) || take(Key::H) {
            if let Some(parent) = &browser.parent {
                result = Intent::Browse(parent.to_string_lossy().into_owned());
            }
        } else if (take(Key::ArrowRight) || take(Key::L))
            && let Some(dir) = browser.dirs.get(browser.selected_idx)
        {
            result = Intent::Browse(dir.path.clone());
        } else if matches!(result, Intent::None)
            && take(Key::Enter)
            && !browser.path_input.trim().is_empty()
        {
            result = Intent::Use;
        }
    }
    if usable > 0.0 {
        egui::Frame::new()
            .fill(t.fx.surface)
            .stroke(Stroke::new(1.0, t.fx.border))
            .corner_radius(t.surface.card_radius)
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .id_salt("workspace-folders")
                    .max_height((usable - 18.0).max(40.0))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        if browser.dirs.is_empty() {
                            kit::hint(ui, if browser.loading() { "Loading…" } else { "No subfolders here." }, t);
                        }
                        for (i, dir) in browser.dirs.iter().enumerate() {
                            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
                            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &dir.name));
                            let selected = i == browser.selected_idx;
                            let p = ui.painter();
                            let (fill, border) = if selected {
                                (t.soft[0], t.line)
                            } else if resp.hovered() {
                                (t.fx.surface_hover, t.fx.border_strong)
                            } else {
                                (t.fx.surface, t.fx.border)
                            };
                            p.rect(r, t.surface.ctrl_radius, fill, Stroke::new(1.0, border), StrokeKind::Inside);
                            let cy = r.center().y;
                            paint_icon(p, Icon::Folder, pos2(r.left() + 16.0, cy), 13.0, t.fx.agent[0]);
                            let g = one_line(ui, &dir.name, ITEM, t.text, (r.width() - 38.0).max(16.0));
                            text_left(p, g, r.left() + 28.0, cy, t.text);
                            if selected {
                                focus_ring(ui, r.shrink(1.5), t.surface.ctrl_radius, t);
                                if browser.reveal {
                                    resp.scroll_to_me(Some(Align::Center));
                                }
                            }
                            if resp.clicked() {
                                result = Intent::Browse(dir.path.clone());
                            }
                        }
                        browser.reveal = false;
                    });
            });
    }
    ui.horizontal(|ui| {
        if kit::button(
            ui,
            Btn::Primary,
            None,
            "Use folder",
            !browser.path_input.trim().is_empty(),
            t,
        ) {
            result = Intent::Use;
        }
        if kit::button(ui, Btn::Ghost, None, "Cancel", true, t) {
            result = Intent::Close;
        }
    });
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orbit::config::ThemeMode;
    use crate::orbit::theme::Theme;
    use egui::{Event, Pos2, RawInput};

    fn run_draw(
        ctx: &egui::Context,
        browser: &mut FileManagerState,
        t: &Tokens,
        events: Vec<Event>,
    ) -> Intent {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
            events,
            ..Default::default()
        };
        let mut intent = Intent::None;
        ctx.run_ui(input, |ui| {
            intent = draw(ui, browser, &[], t);
        })
        .textures_delta
        .clear();
        intent
    }

    fn key(key: Key) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
    }

    #[test]
    fn enter_selects_current_folder_and_respects_new_folder_input() {
        let ctx = egui::Context::default();
        let theme = Theme::load(ThemeMode::Dark);
        let t = Tokens::build(&theme, None, 0.0, 1.0);
        let mut browser = FileManagerState::demo();

        assert_eq!(run_draw(&ctx, &mut browser, &t, Vec::new()), Intent::None);
        // Pressing Enter while browsing confirms the workspace (`Intent::Use`).
        assert_eq!(run_draw(&ctx, &mut browser, &t, vec![key(Key::Enter)]), Intent::Use);

        // Pressing Enter in the inline "New folder" field creates the folder instead of closing.
        browser.creating = Some(CreateKind::Dir);
        browser.focus_new_name = true;
        browser.new_name = "scratch".to_owned();
        assert_eq!(run_draw(&ctx, &mut browser, &t, Vec::new()), Intent::None);
        assert_eq!(
            run_draw(&ctx, &mut browser, &t, vec![key(Key::Enter)]),
            Intent::Create("scratch".to_owned())
        );

        // Pressing Enter on an empty "New folder" field does not fall through to `Intent::Use`.
        browser.focus_new_name = true;
        browser.new_name.clear();
        assert_eq!(run_draw(&ctx, &mut browser, &t, Vec::new()), Intent::None);
        assert_eq!(run_draw(&ctx, &mut browser, &t, vec![key(Key::Enter)]), Intent::None);
    }
}
