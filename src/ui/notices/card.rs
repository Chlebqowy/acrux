//! The cards, built from Orbit mobile's parts: the toast's floating surface
//! (`Floating::Toast`) for finished turns, the permission card's (`Floating::PermissionCard`)
//! for approvals and questions, the drawer's agent tag, `.btn-xs` buttons and the toast's
//! float-in. Newest at the bottom; only it shows its keys.

use std::sync::Arc;

use egui::emath::TSTransform;
use egui::{Align2, Galley, Id, LayerId, Order, Pos2, Rect, Sense, Ui, pos2, vec2};

use super::super::tip::Tip;
use super::{Do, Notice, apply};
use crate::orbit::notify::Kind;
use crate::ui::Acrux;
use crate::ui::fx::{self, Env, Floating, Fx, Motion};
use crate::ui::icons::Icon;
use crate::ui::style::Tokens;
use crate::ui::typography::{CAPTION, CODE_LINE, ITEM, KICKER, META, TEXT};
use crate::ui::widgets::{Btn, icon_button, interact, tag, xs_button, xs_width};

/// Gap between the stack and the conversation's edges.
pub const MARGIN: f32 = 12.0;
const MAX_W: f32 = 360.0;
const PAD: f32 = 14.0;
const GAP: f32 = 8.0;
/// Cards shown at once; older ones wait under a "+N earlier" line.
const SHOWN: usize = 4;
const BUTTON_H: f32 = 28.0;

/// Draws the stack in `stage`'s bottom-right corner (above anything in the body), and lets
/// cards that were on screen for the timeout fade out.
pub fn show(ui: &Ui, acrux: &mut Acrux, stage: Rect) {
    if acrux.notices.list.is_empty() {
        return;
    }
    let ctx = ui.ctx().clone();
    let t = acrux.tokens.clone();
    let env = Env { t: &t.fx, frost: acrux.frost, busy: false, launching: false, fx: Fx::of(&ctx) };
    let width = MAX_W.min(stage.width() - 2.0 * MARGIN);
    let now = ctx.input(|i| i.time);
    // The timer only runs while the cards can be read.
    let window = ctx.input(|i| i.viewport().focused.unwrap_or(true));
    let timeout = f64::from(acrux.prefs.notify_timeout_secs);
    let mut drawn = Vec::new();
    let mut gone = Vec::new();
    let mut acts = Vec::new();
    if width >= 160.0 {
        let list = &acrux.notices.list;
        let mut hidden = list.len().saturating_sub(SHOWN);
        let shown: Vec<Notice> = list[hidden..].to_vec();
        let mut bottom = super::corner(stage).y;
        let left = super::corner(stage).x - width;
        for (i, notice) in shown.iter().enumerate().rev() {
            let last = i + 1 == shown.len();
            let agent = acrux.agent_tokens(notice.event.agent);
            let label = acrux.tabs.iter().find(|tab| tab.id == notice.tab).map(|tab| tab.label()).unwrap_or_default();
            let layout = Layout::new(ui, notice, &label, last, width, &t);
            let rect = Rect::from_min_size(pos2(left, bottom - layout.height), vec2(width, layout.height));
            if rect.top() < stage.top() + MARGIN {
                hidden += i + 1;
                break;
            }
            let open = timeout <= 0.0 || !window || now - notice.born < timeout;
            let drew = card(&ctx, notice, &layout, rect, open, &t, &agent, &env, &mut acts);
            if drew.mounted {
                // Hovered (or the window is away): its timer waits.
                drawn.push((notice.id, drew.hovered || !window));
            } else {
                gone.push(notice.id);
            }
            bottom = rect.top() - GAP;
        }
        if hidden > 0 {
            let text = format!("+{hidden} earlier");
            let g = CAPTION.galley(ui, &text, t.muted);
            egui::Area::new(Id::unique("acrux-notices-more"))
                .order(Order::Foreground)
                .interactable(false)
                .pivot(Align2::RIGHT_BOTTOM)
                .fixed_pos(pos2(super::corner(stage).x - 4.0, bottom))
                .show(&ctx, |ui| {
                    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                    ui.painter().galley(r.min, g, t.muted);
                });
        }
    }
    // Restart the timer of cards that can't be read now (hovered, out of sight, window away),
    // and wake up when the next one runs out.
    let mut next: Option<f64> = None;
    for notice in &mut acrux.notices.list {
        match drawn.iter().find(|(id, _)| *id == notice.id) {
            Some((_, false)) => {
                let left = timeout - (now - notice.born);
                if timeout > 0.0 && left > 0.0 {
                    next = Some(next.map_or(left, |n| n.min(left)));
                }
            }
            _ => notice.born = now,
        }
    }
    if let Some(left) = next {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
    }
    if !gone.is_empty() {
        acrux.notices.list.retain(|n| !gone.contains(&n.id));
        ctx.request_repaint();
    }
    for (id, what) in acts {
        apply(acrux, Some(id), what);
    }
}

/// A card's text, laid out for its width.
struct Layout {
    kicker: Arc<Galley>,
    title: Arc<Galley>,
    summary: Arc<Galley>,
    /// The bottom card's buttons (label, what, kind) and their key line.
    buttons: Vec<(&'static str, Do, Btn)>,
    keys: Option<Arc<Galley>>,
    height: f32,
}

impl Layout {
    fn new(ui: &Ui, notice: &Notice, label: &str, last: bool, width: f32, t: &Tokens) -> Self {
        let inner = width - 2.0 * PAD;
        let event = &notice.event;
        let kicker = KICKER.galley(ui, &event.kind.label().to_uppercase(), t.muted);
        let title_text = if label.is_empty() { event.source() } else { label.to_owned() };
        let title = crate::ui::paint::one_line(ui, &title_text, ITEM, t.text, inner - 24.0);
        let mut job = TEXT.job(&event.summary, t.text2, inner);
        job.wrap.max_rows = if last { 3 } else { 2 };
        let summary = ui.fonts_mut(|f| f.layout_job(job));
        let buttons: Vec<(&'static str, Do, Btn)> = match (last, event.kind) {
            (false, _) => Vec::new(),
            (true, Kind::Approval) => {
                vec![("Allow", Do::Allow, Btn::Primary), ("Deny", Do::Deny, Btn::Danger), ("Open", Do::Open, Btn::Secondary), ("Dismiss", Do::Dismiss, Btn::Ghost)]
            }
            (true, _) => vec![("Open", Do::Open, Btn::Primary), ("Dismiss", Do::Dismiss, Btn::Ghost)],
        };
        // The keys as the mode cards show them (mono, accent), each before what it does.
        let keys = last.then(|| {
            let mut job = egui::text::LayoutJob { wrap: egui::text::TextWrapping { max_width: inner, max_rows: 2, ..Default::default() }, ..Default::default() };
            for (i, (name, what, _)) in buttons.iter().enumerate() {
                let sep = if i == 0 { "" } else { "   " };
                job.append(&format!("{sep}{}", crate::ui::commands::key_text(what.key())), 0.0, CODE_LINE.format(t.accent_strong));
                job.append(&format!(" {}", name.to_lowercase()), 0.0, META.format(t.text2));
            }
            ui.fonts_mut(|f| f.layout_job(job))
        });
        let mut height = PAD + kicker.size().y.max(18.0) + 4.0 + title.size().y + 4.0 + summary.size().y + PAD;
        if !buttons.is_empty() {
            height += 10.0 + BUTTON_H;
        }
        if let Some(keys) = &keys {
            height += 6.0 + keys.size().y;
        }
        Self { kicker, title, summary, buttons, keys, height }
    }
}

/// What a card did this frame.
struct Drew {
    /// Still on screen (false once its fade-out ended).
    mounted: bool,
    hovered: bool,
}

/// One card in its own layer (for the float-in and fade-out), with its surface, text and
/// controls. `open` false: it is timing out.
#[allow(clippy::too_many_arguments)]
fn card(ctx: &egui::Context, notice: &Notice, layout: &Layout, rect: Rect, open: bool, t: &Tokens, agent: &Tokens, env: &Env<'_>, acts: &mut Vec<(u64, Do)>) -> Drew {
    let area_id = Id::unique(("acrux-notice", notice.id));
    let p = fx::presence(ctx, area_id.with("presence"), open, Motion::FloatToast);
    if !p.mounted {
        return Drew { mounted: false, hovered: false };
    }
    let mut hovered = false;
    egui::Area::new(area_id)
        .order(Order::Foreground)
        .fade_in(false)
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(rect.size(), Sense::hover());
            ctx.set_transform_layer(ui.layer_id(), p.transform(rect));
            ui.set_opacity(p.opacity);
            ui.set_clip_rect(rect.expand(40.0));
            hovered = ui.rect_contains_pointer(rect);
            let surface = if notice.event.kind == Kind::Finished { Floating::Toast } else { Floating::PermissionCard };
            fx::floating(ui.painter(), rect, surface, env);
            // Clicking a card without buttons opens it (drawn first: the controls sit on top).
            if layout.buttons.is_empty() && interact(ui, rect, ("open", notice.id), "Open the conversation", true, None).clicked() {
                acts.push((notice.id, Do::Open));
            }
            body(ui, notice, layout, rect, t, agent, acts);
        });
    if !p.animating {
        ctx.set_transform_layer(LayerId::new(Order::Foreground, area_id), TSTransform::IDENTITY);
    }
    Drew { mounted: true, hovered }
}

fn body(ui: &Ui, notice: &Notice, layout: &Layout, rect: Rect, t: &Tokens, agent: &Tokens, acts: &mut Vec<(u64, Do)>) {
    let p = ui.painter();
    let inner = rect.shrink(PAD);
    let mut y = inner.top();
    // Kind on the left, the agent's tag on the right (the drawer's session tag), then a close
    // button on cards that have no Dismiss button of their own.
    let row_h = layout.kicker.size().y.max(18.0);
    let cy = y + row_h / 2.0;
    p.galley(pos2(inner.left(), cy - layout.kicker.size().y / 2.0), layout.kicker.clone(), t.muted);
    let mut right = inner.right();
    if layout.buttons.is_empty() {
        let close = Rect::from_center_size(pos2(right - 9.0, cy), vec2(22.0, 22.0));
        if icon_button(ui, close, "Dismiss", Icon::Close, 12.0, true, t).clicked() {
            acts.push((notice.id, Do::Dismiss));
        }
        right = close.left() - 6.0;
    }
    tag(ui, right, cy, notice.event.agent.short_label(), &agent.soft_grad(), agent.accent_strong);
    y += row_h + 4.0;
    p.galley(Pos2::new(inner.left(), y), layout.title.clone(), t.text);
    y += layout.title.size().y + 4.0;
    p.galley(Pos2::new(inner.left(), y), layout.summary.clone(), t.text2);
    y += layout.summary.size().y;
    if !layout.buttons.is_empty() {
        y += 10.0;
        let mut x = inner.left();
        for (label, what, kind) in &layout.buttons {
            let w = xs_width(ui, None, label, *kind);
            let b = Rect::from_min_size(pos2(x, y), vec2(w, BUTTON_H));
            let hint = format!("{label} ({})", crate::ui::commands::key_text(what.key()));
            if xs_button(ui, b, *kind, None, label, true, t).tip(hint).clicked() {
                acts.push((notice.id, *what));
            }
            x = b.right() + 6.0;
        }
        y += BUTTON_H;
    }
    if let Some(keys) = &layout.keys {
        y += 6.0;
        p.galley(pos2(inner.left(), y), keys.clone(), t.muted);
    }
}
