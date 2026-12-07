//! Orbit mobile's `.meta-pill` (`agy-pocket/android-egui/src/composer.rs` `Pill`, `paint_pill`,
//! `neutral_sweep`, copied): the workspace, model, mode and effort selectors. Per-kind gradient
//! and border, inset highlight, hover tween and glint, `:active { scale(.95) }`, and a lead
//! (mode dot, effort bars or icon). Desktop adds the path text and keeps hover while open.

use egui::emath::TSTransform;
use egui::{Color32, Rect, Response, Ui, pos2};

use crate::ui::fx::{self, Ease};
use crate::ui::icons::{Icon, paint_icon};
use crate::ui::paint::{mix, one_line, path_tail};
use crate::ui::style::{S1, S2, Tokens};
use crate::ui::typography::{CONTROL, PATH_VALUE};
use crate::ui::widgets::DISABLED;

/// `.meta-pill` min-height.
pub const HEIGHT: f32 = 30.0;
/// `.pill-dot` diameter.
const DOT: f32 = 7.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Exec,
    Edit,
    Search,
    Read,
}

impl Tone {
    /// Mobile's `modes_for` tones, for every agent's mode ids.
    pub fn of_mode(id: &str) -> Self {
        let id: String = id.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
        match id.as_str() {
            "plan" | "chat" | "suggest" => Self::Search,
            "acceptedits" | "autoedit" => Self::Edit,
            "manual" | "default" | "ask" | "readonly" => Self::Read,
            _ => Self::Exec,
        }
    }

    /// `--tone-<t>` and `--tone-<t>-2`.
    fn colours(self, t: &Tokens) -> (Color32, Color32) {
        let c = match self {
            Self::Exec => t.success,
            Self::Edit => t.warning,
            Self::Search => t.purple,
            Self::Read => t.info,
        };
        let c2 = if self == Self::Edit { t.fx.tone_edit_2 } else { mix(t.ramp[2], 0.5, c) };
        (c, c2)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    /// `.pill-mode .mode-tone-*`
    Mode(Tone),
    /// `.pill-model`
    Model,
    /// `.meta-pill`
    Neutral,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lead {
    /// `.pill-dot` (7 px, tone, glow 6 px)
    Dot,
    /// `.effort-bars`: `n` bars, the first `on + 1` lit.
    Bars { n: usize, on: usize },
    Icon(Icon, f32),
}

impl Lead {
    /// Width including the 4 px gap after it.
    fn width(self) -> f32 {
        S1 + match self {
            Lead::Dot => DOT,
            Lead::Bars { n, .. } => n as f32 * 3.0 + n.saturating_sub(1) as f32 * 2.0,
            Lead::Icon(_, size) => size,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Pill {
    pub kind: Kind,
    pub lead: Lead,
    pub text: String,
    /// Show the end of the text when it doesn't fit.
    pub path: bool,
}

impl Pill {
    /// Border + padding around lead and text.
    const FRAME: f32 = 2.0 + 2.0 * S2;

    /// The width it takes, at most `max`.
    pub fn width(&self, ui: &Ui, max: f32) -> f32 {
        let style = if self.path { PATH_VALUE } else { CONTROL };
        let text = style.galley(ui, &self.text, Color32::WHITE).size().x;
        (Self::FRAME + self.lead.width() + text).ceil().min(max)
    }

    pub fn paint(&self, ui: &mut Ui, t: &Tokens, rect: Rect, r: &Response, enabled: bool, open: bool) {
        let hovered = enabled && (open || r.hovered() || r.is_pointer_button_down_on());
        let pressed = enabled && r.is_pointer_button_down_on();
        let h = fx::tween(ui.ctx(), r.id.with("hover"), if hovered { 1.0 } else { 0.0 }, 0.18, Ease::STANDARD);
        let lerp = |a: Color32, b: Color32| a.lerp_to_gamma(b, h);
        let tint = |c: Color32, a: f32| c.gamma_multiply(a);
        let (bg, border, fg) = match self.kind {
            Kind::Mode(tone) => {
                let (c, c2) = tone.colours(t);
                ([lerp(tint(c, 0.14), tint(c, 0.22)), lerp(tint(c2, 0.12), tint(c2, 0.18))], tint(c, 0.35), c)
            }
            Kind::Model => ([tint(t.fx.agent[0], 0.24), tint(t.fx.agent[2], 0.24)], t.line, t.accent_strong),
            Kind::Neutral => (
                [lerp(t.raised, t.hover), lerp(mix(t.ramp[1], 0.10, t.raised), mix(t.ramp[1], 0.16, t.raised))],
                t.border,
                lerp(t.text2, t.text),
            ),
        };
        let radius = t.surface.pill_radius(HEIGHT);
        let bw = t.surface.border_subtle;
        let scale = if pressed { 0.95 } else { 1.0 };
        let transform = TSTransform::new(rect.center().to_vec2() * (1.0 - scale), scale);
        ui.with_visual_transform(transform, |ui| {
            let mut p = ui.painter().clone();
            if !enabled {
                p.multiply_opacity(DISABLED);
            }
            fx::fill_rrect(&p, rect, radius, fx::Fill::Linear(120.0, &[(0.0, bg[0]), (1.0, bg[1])]));
            fx::ring(&p, rect, radius, bw, |_| border);
            if enabled && t.surface.glass_strength > 0.05 {
                let (pr, pc) = fx::padding_box(rect, radius, bw);
                fx::inset_highlight(&p, pr, pc, 1.0, Color32::from_white_alpha(36));
                fx::pill_glint(&p, r.id.with("glint"), rect, radius, hovered);
            }
            let cy = rect.center().y;
            let x = rect.left() + 1.0 + S2;
            match self.lead {
                Lead::Dot => {
                    let c = pos2(x + DOT / 2.0, cy);
                    fx::glow_circle(&p, c, DOT / 2.0, 6.0, fg);
                    p.circle_filled(c, DOT / 2.0, fg);
                }
                Lead::Bars { n, on } => {
                    // mobile's four heights; five levels step evenly between the same ends
                    let heights: &[f32] = if n > 4 { &[4.0, 6.0, 8.0, 10.0, 12.0] } else { &[4.0, 7.0, 10.0, 12.0] };
                    for (i, bh) in heights.iter().take(n).enumerate() {
                        let left = x + i as f32 * 5.0;
                        let bar = Rect::from_min_max(pos2(left, cy + 6.0 - bh), pos2(left + 3.0, cy + 6.0));
                        let lit = i <= on;
                        if lit {
                            fx::box_shadows(&p, bar, 1.0, &[fx::BoxShadow::new(0.0, 0.0, 6.0, 0.0, tint(t.warning, 0.75))]);
                        }
                        p.rect_filled(bar, 1.0, if lit { t.warning } else { t.border_strong });
                    }
                }
                Lead::Icon(icon, size) => paint_icon(&p, icon, pos2(x + size / 2.0, cy), size, fg),
            }
            let x = x + self.lead.width();
            // half a point of slack: the width was rounded from this same text
            let width = (rect.right() - 1.0 - S2 - x).max(1.0) + 0.5;
            let g = if self.path {
                path_tail(ui, &self.text, PATH_VALUE, fg, width)
            } else {
                one_line(ui, &self.text, CONTROL, fg, width)
            };
            p.galley(pos2(x, cy - g.size().y / 2.0), g, fg);
        });
    }
}
