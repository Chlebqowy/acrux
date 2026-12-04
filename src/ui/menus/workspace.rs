//! Orbit Android's Workspace folder picker, using Acrux's local filesystem browser.

use std::path::{Path, PathBuf};

use egui::{Align, Id, Key, Layout, Modifiers, Rect, Sense, Ui, UiBuilder, pos2, vec2};

use super::settings::kit::{self, Input};
use crate::orbit::state::{PickerKind, PickerOption};
use crate::ui::file_manager::{CreateKind, FileManagerState};
use crate::ui::fx::{self, Env, Floating, Motion};
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::style::{S2, S3, Tokens};
use crate::ui::typography::{CONTROL, TEXT, TEXT_BOLD};
use crate::ui::widgets::{self, Btn};
use crate::ui::{Acrux, Overlay};

pub(in crate::ui) fn open(acrux: &mut Acrux) {
    if acrux.overlay == Overlay::Workspace {
        close(acrux);
        return;
    }
    let Some(state) = acrux.active_state() else { return };
    let mut browser = if acrux.demo.is_some() {
        FileManagerState::demo()
    } else {
        FileManagerState::new(Some(PathBuf::from(&state.cwd)))
    };
    if !browser.demo && Path::new(&state.cwd) != browser.cwd.as_path() {
        browser.browse_str(&state.cwd);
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

#[derive(Default)]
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
    let t = &acrux.tokens;
    let screen = ctx.content_rect();
    let width = (screen.width() - 2.0 * S3).clamp(1.0, 480.0);
    let top = screen.top() + (screen.height() * 0.1).clamp(S2, 48.0);
    let height = (screen.bottom() - top - S3).clamp(1.0, 520.0);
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
    let intent = egui::Area::new(Id::unique("acrux-workspace"))
        .order(egui::Order::Foreground)
        .fixed_pos(panel.min)
        .constrain(false)
        .fade_in(false)
        .show(ctx, |ui| {
            ui.set_opacity(p.opacity);
            ui.interact(panel, Id::unique("acrux-workspace-hit"), Sense::click());
            fx::floating(ui.painter(), panel, Floating::WorkspacePopover, env);
            let mut child = ui.new_child(UiBuilder::new().max_rect(panel.shrink(S3)));
            child.set_clip_rect(panel.intersect(ctx.content_rect()));
            draw(&mut child, &mut browser, recent, t)
        })
        .inner;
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
                browser.browse_str(&path);
                if browser.dir_error.is_empty() {
                    let path = browser.cwd.to_string_lossy().into_owned();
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
        let (icon, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
        paint_icon(ui.painter(), Icon::Folder, icon.center(), 15.0, t.accent);
        ui.label(egui::RichText::new("Workspace folder").font(TEXT_BOLD.font_id()).color(t.text));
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
        } else if !empty && path.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            result = Intent::Use;
        }
    });
    ui.horizontal_wrapped(|ui| {
        if let Some(home) = &browser.home
            && kit::pill(ui, Some(Icon::Folder), "Home", false, t)
        {
            result = Intent::Browse(home.to_string_lossy().into_owned());
        }
        if let Some(parent) = &browser.parent
            && kit::pill(ui, None, "Up", false, t)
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
            let width = (ui.available_width() - 152.0).max(56.0);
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
            if kit::button(ui, Btn::Secondary, None, "Create", enabled, t)
                || enabled && name.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
            {
                result = Intent::Create(browser.new_name.clone());
            }
            if kit::button(ui, Btn::Ghost, None, "Cancel creation", true, t) {
                browser.creating = None;
                browser.new_name.clear();
            }
        });
    }
    if !browser.dir_error.is_empty() {
        ui.label(egui::RichText::new(&browser.dir_error).font(TEXT.font_id()).color(t.danger));
    }

    let usable = (ui.available_height() - 42.0).max(0.0);
    let typing = ui.memory(|m| {
        m.focused().is_some_and(|id| egui::TextEdit::load_state(ui.ctx(), id).is_some())
    });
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
        }
    }
    if usable > 0.0 {
        egui::ScrollArea::vertical()
            .id_salt("workspace-folders")
            .max_height(usable)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if browser.dirs.is_empty() {
                    kit::hint(ui, "No subfolders here.", t);
                }
                for (i, dir) in browser.dirs.iter().enumerate() {
                    let (r, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
                    let selected = i == browser.selected_idx;
                    let kind = if selected { Btn::Secondary } else { Btn::Ghost };
                    let response = ui
                        .push_id(i, |ui| {
                            widgets::button(
                                ui,
                                r,
                                kind,
                                8.0,
                                Some((Icon::Folder, 13.0)),
                                &dir.name,
                                true,
                                t,
                            )
                        })
                        .inner;
                    if selected && browser.reveal {
                        response.scroll_to_me(Some(Align::Center));
                    }
                    if response.clicked() {
                        result = Intent::Browse(dir.path.clone());
                    }
                }
                browser.reveal = false;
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
