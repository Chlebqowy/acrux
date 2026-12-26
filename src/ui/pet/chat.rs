//! The spirit in the conversation: where it sits, and picking it up.
use super::live::Live;
use super::paint::{self, BODY, SIZE};
use super::{Fx, Pet};
use crate::ui::fx::{self, Env, Floating};
use crate::ui::style::Tokens;
use crate::ui::typography::TEXT;
use egui::{CursorIcon, Id, Pos2, Rect, Sense, Shape, Ui, Vec2, vec2};

/// How long its own spot must stay clear before it returns there.
const RETURN_SECS: f64 = 1.;
const BUBBLE_W: f32 = 240.;
const PAD: Vec2 = vec2(12., 8.);
const GAP: f32 = 8.;

#[derive(Default)]
pub(crate) struct Outcome {
    pub clicked: bool,
    pub moved: bool,
}

/// Yields to transcript content without changing scroll position or wrapping: from the spot the
/// user chose to the corner, and from there out of sight.
pub(crate) fn show(
    ui: &mut Ui,
    pet: &mut Pet,
    live: &mut Live,
    t: &Tokens,
    env: &Env<'_>,
    area: Rect,
) -> Outcome {
    let mut out = Outcome::default();
    let range = area.shrink(SIZE / 2.);
    if pet.hidden || range.is_negative() {
        live.held = false;
        return out;
    }
    let fx = Fx::of(ui.ctx());
    let free = |center| !occupied(ui, area, footprint(center));
    let corner = range.right_bottom();
    let chosen = pet.place.map(|[x, y]| {
        range.min + vec2(x.clamp(0., 1.), y.clamp(0., 1.)) * range.size()
    });
    let mut target = free(corner).then_some(corner);
    if let Some(chosen) = chosen {
        if free(chosen) {
            let since = *live.clear_since.get_or_insert(fx.time);
            if fx.time - since >= RETURN_SECS || target.is_none() || live.at.is_none() {
                target = Some(chosen);
            }
        } else {
            live.clear_since = None;
        }
    }

    // A resized stage moves it at once; anything else is a glide.
    if live.stage.replace(area) != Some(area) {
        live.at = None;
        live.held = false;
        if chosen.is_some_and(free) {
            target = chosen;
            live.clear_since = Some(fx.time - RETURN_SECS);
        }
    }
    if !live.held {
        let Some(target) = target else {
            live.at = None;
            return out;
        };
        let from = live.at.filter(|_| fx.full()).unwrap_or(target);
        let ease = 1. - (-ui.input(|i| i.stable_dt).min(0.1) * 9.).exp();
        live.at = Some(from + (target - from) * ease);
    }
    let Some(mut center) = live.at else { return out };

    // Not focusable: `/pet` is the keyboard's way in.
    let response = ui
        .interact(
            Rect::from_center_size(center, Vec2::splat(BODY)),
            Id::unique("acrux-pet-body"),
            Sense::CLICK | Sense::DRAG,
        )
        .on_hover_cursor(CursorIcon::Grab);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &pet.name));
    out.clicked = response.clicked();
    if response.dragged() {
        let moved = response.drag_delta();
        center = range.clamp(center + moved);
        live.at = Some(center);
        live.held = true;
        live.swing(moved.x);
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    } else if live.held {
        live.held = false;
        // Dropped on text it glides back to where it was.
        if !occupied(ui, area, footprint(center)) {
            let at = (center - range.min) / range.size().max(Vec2::splat(1.));
            pet.place = Some([at.x, at.y]);
            live.clear_since = Some(fx.time - RETURN_SECS);
            out.moved = true;
        }
    }
    let pose = live.pose(pet, center, ui.input(|i| i.pointer.hover_pos()));
    paint::draw(ui, pet, t, Rect::from_center_size(center, Vec2::splat(SIZE)), &pose);
    if !live.held {
        speech(ui, pet, live, t, env, area, center);
    }
    out
}

/// Its comment, on the popovers' surface: above it, beside it where that hides no text, or below
/// it at the top of the chat. A click dismisses it.
fn speech(
    ui: &mut Ui,
    pet: &Pet,
    live: &mut Live,
    t: &Tokens,
    env: &Env<'_>,
    area: Rect,
    star: Pos2,
) {
    let fx = Fx::of(ui.ctx());
    let Some((text, fade, left)) = live.speech(fx) else { return };
    if !fx.full() {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left));
    }
    let width = (area.width() - 2. * GAP).min(BUBBLE_W) - 2. * PAD.x;
    let galley = TEXT.galley_wrapped(ui, &text, t.text, width);
    let size = galley.size() + 2. * PAD;
    let room = area.shrink(GAP);
    let reach = BODY / 2. + GAP;
    let fit = |center: Pos2| {
        let half = size / 2.;
        let min = room.min + half;
        Rect::from_center_size(center.clamp(min, (room.max - half).max(min)), size)
    };
    let up = fit(star - vec2(0., reach + size.y / 2.));
    let down = fit(star + vec2(0., reach + size.y / 2.));
    let side = |dir: f32| fit(star + vec2(dir * (reach + size.x / 2.), 0.));
    let star_box = Rect::from_center_size(star, Vec2::splat(BODY));
    let spots = [up, side(-1.), side(1.), down].map(|r| (r, !r.intersects(star_box)));
    let rect = spots
        .iter()
        .find(|(r, clear)| *clear && !occupied(ui, area, *r))
        .or_else(|| spots.iter().find(|(_, clear)| *clear))
        .map_or(up, |(r, _)| *r);

    let response = ui.interact(rect, Id::unique("acrux-pet-speech"), Sense::CLICK);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{}: {text}", pet.name))
    });
    let mut p = ui.painter().with_clip_rect(area);
    p.multiply_opacity(fade);
    fx::floating(&p, rect, Floating::WorkspacePopover, env);
    p.galley(rect.min + PAD, galley, t.text);
    if response.clicked() {
        live.hush();
    }
}

fn footprint(center: Pos2) -> Rect {
    Rect::from_center_size(center, Vec2::splat(SIZE)).shrink(SIZE / 8.)
}

fn occupied(ui: &Ui, area: Rect, footprint: Rect) -> bool {
    if crate::ui::mode::guide_cards(ui.ctx()).iter().any(|g| g.intersects(footprint)) {
        return true;
    }
    ui.ctx().graphics(|g| {
        g.get(ui.layer_id()).is_some_and(|list| {
            list.all_entries().any(|entry| {
                if !matches!(entry.shape, Shape::Text(_) | Shape::Rect(_))
                    || !entry.clip_rect.intersects(footprint)
                {
                    return false;
                }
                let bounds = entry.shape.visual_bounding_rect();
                // The chat's background spans the entire stage.
                !bounds.contains_rect(area.shrink(2.))
                    && bounds.intersect(entry.clip_rect).intersects(footprint)
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, pos2};

    const AREA: Rect = Rect { min: Pos2::ZERO, max: pos2(800., 600.) };

    struct Chat {
        ctx: egui::Context,
        tokens: Tokens,
        pet: Pet,
        live: Live,
        time: f64,
    }
    impl Chat {
        fn new() -> Self {
            let tokens = Tokens::build(&crate::orbit::theme::Theme::deep_space(), None, 0., 1.);
            let (ctx, pet) = (egui::Context::default(), Pet::roll([128; 11]));
            Self { ctx, tokens, pet, live: Live::default(), time: 0. }
        }
        /// One frame with a line of transcript in the top left corner.
        fn frame(&mut self, events: Vec<Event>) -> Outcome {
            self.time += 0.1;
            let input = egui::RawInput {
                screen_rect: Some(AREA),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let mut out = Outcome::default();
            let Self { ctx, tokens, pet, live, .. } = self;
            ctx.run_ui(input, |ui| {
                let block = Rect::from_min_size(pos2(20., 20.), vec2(200., 100.));
                ui.painter().rect_filled(block, 0., tokens.text);
                let env = Env {
                    t: &tokens.fx,
                    frost: None,
                    busy: false,
                    launching: false,
                    fx: Fx::of(ui.ctx()),
                };
                out = show(ui, pet, live, tokens, &env, AREA);
            })
            .textures_delta
            .clear();
            out
        }
        fn at(&self) -> Pos2 {
            self.live.at.unwrap()
        }
        fn drag(&mut self, to: Pos2) -> Outcome {
            let from = self.at();
            let button = |pos, pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(from)]);
            self.frame(vec![button(from, true)]);
            self.frame(vec![Event::PointerMoved(from.lerp(to, 0.5))]);
            self.frame(vec![Event::PointerMoved(to)]);
            assert!(self.live.held);
            self.frame(vec![button(to, false)])
        }
    }

    #[test]
    fn it_stays_where_it_is_dropped_but_never_on_text() {
        let mut chat = Chat::new();
        chat.frame(vec![]);
        let corner = AREA.shrink(SIZE / 2.).right_bottom();
        assert_eq!(chat.at(), corner);

        assert!(chat.drag(pos2(400., 300.)).moved);
        let place = chat.pet.place;
        for _ in 0..30 {
            chat.frame(vec![]);
        }
        assert!(chat.at().distance(pos2(400., 300.)) < 8., "{:?}", chat.at());

        assert!(!chat.drag(pos2(120., 100.)).moved);
        for _ in 0..30 {
            chat.frame(vec![]);
        }
        assert_eq!(chat.pet.place, place);
        assert!(chat.at().distance(pos2(400., 300.)) < 8., "{:?}", chat.at());
    }

    #[test]
    fn a_click_opens_it_and_a_drag_does_not() {
        let mut chat = Chat::new();
        chat.frame(vec![]);
        let pos = chat.at();
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        chat.frame(vec![Event::PointerMoved(pos)]);
        chat.frame(vec![button(true)]);
        assert!(chat.frame(vec![button(false)]).clicked);
        assert_eq!(chat.pet.place, None);
        assert!(!chat.drag(pos2(400., 300.)).clicked);
    }
}
