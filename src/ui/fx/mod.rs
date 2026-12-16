//! Copied from Orbit mobile (`agy-pocket/android-egui/src/fx.rs`) and adapted to Acrux: its own
//! [`Effects`], Acrux's `ThemeMode` (Paper gets the flat themes' set), and [`Tokens::resolve`]
//! taking the sky's mesh hues and the agent colours instead of mobile's `Palette`. Acrux paints
//! its own sky, so the backdrop rows of the table below don't apply here.
//!
//! Orbit's visual effects, ported 1:1 from the web UI (`web/src/styles.css` keyframes and the
//! rules that use them, `theme.css` glass tokens, `components/FxDecor.tsx` + `fx.ts` decor
//! tiles, `hooks/usePresence.ts`). Every function takes the rect/radius/colours it paints and an
//! [`Fx`] (time + Full/Fast), so the surfaces apply them where the web does (table below).
//!
//! How it is drawn (60 fps on a mid-range phone): everything is meshes with per-vertex colours
//! (CSS gradients interpolate linearly in sRGB, and so do egui's vertex colours, so a 2-stop band
//! between gradient stops is exact), plus one radial texture made once per context for two-stop
//! radial gradients. The renderer uses that texture for the glow layers. Nothing is rasterised
//! per frame; colour springs cost nothing extra. Loops use CSS durations, delays and easings
//! (`cubic-bezier` solved exactly). Fast = decorative loops parked on their first frame and no
//! backdrop blur, exactly like `:root[data-effects='fast']`; entry/exit motion still plays.
//! Only Full keeps requesting frames (and only while a loop is on screen).
//!
//! # Effect -> web selectors (apply each effect exactly here)
//! Selector lists come from grepping every `animation:`, `backdrop-filter`, `border-box`
//! gradient and decor mount in `styles.css` / the TSX (later rules win; dead rules noted).
//!
//! | Effect (this module) | Web selectors (styles.css line) | Notes |
//! |---|---|---|
//! | [`glass`] solid `--glass` + [`Frost`] blur 16 sat 140 | `.topbar` (115) | via [`topbar`] |
//! | [`glass`] `color-mix(--glass 82%)` + blur 12 | `.workspace-bar` (315), border-bottom `--border` | |
//! | [`glass`] `--glass` + blur 12 | `.banner` (1360; `.banner-error` adds a 120deg danger tint, 3490), `.steps-card` (1410: `--glass-grad` 3435 + `--shadow-card`) | |
//! | [`glass`] `--glass-strong-grad` + blur 18/20 | `.composer` (2500, 3428), `.drawer` (467, 3428), `.tui-input-bar` (2814, 3428, no blur) | via [`composer`], [`drawer`] |
//! | [`glass`] glass-strong + [`menu_blobs`] + blur 22 | `.slash-menu`, `.workspace-popover` (4973), `.modal-sheet` (4994, no blur) | via [`floating`] |
//! | [`glass`] tone tint + glass-strong + blur 16 | `.usage-notice` (5150) | via [`floating`] |
//! | blur 2 | `.drawer-backdrop` (456) | not drawn (2 px blur of a scrim is invisible) |
//! | [`menu_blobs`] `menu-blob-drift` 12 s | `.slash-menu`, `.workspace-popover` (4986) | Fast: parked (web parks the popover; the slash menu's drift is parked here too, see "Fast") |
//! | [`menu_blobs`] `menu-blob-drift` 13 s | `.dir-picker` (4854; bg `--glass` 4859) | |
//! | [`menu_blobs`] `menu-blob-drift-4` 11 s / 13 s | `.toast` (5031), `.permission-card` (5036) | 2 blobs |
//! | [`menu_blobs`] [`BlobMotion::SheetTiles`] (static, repeat-y) | `.modal-sheet` (4996) | |
//! | [`decor_blobs`] (`FxDecor kind="blobs"`, `fx-drift` 13 s) | `.drawer` (Drawer.tsx:206), `.unavailable-callout` (ChatView.tsx:622), `.editor-home-card` (EditorHome.tsx:32) | CSS blobs on these are `background-image: none` (5605) |
//! | [`ribbons`] (`FxDecor kind="ribbons"`, `fx-sway` 7 s busy) | `.topbar` (App.tsx:2877), `.drawer` (Drawer.tsx:207), `.composer` (Composer.tsx:353) | strengths `--ribbon-a..c` per theme |
//! | [`edge_h`] (`FxDecor kind="edge" .fx-edge-bottom`, `fx-slide` 2.4 s busy) | `.topbar` bottom 2 px, opacity .9 (App.tsx:2878) | + glow `.topbar::after` box-shadow 0 0 10px a2 45% |
//! | [`edge_v`] (`kind="edge-v" .fx-edge-right`, `fx-slide-v` 2.4 s busy) | `.drawer` right 2 px, opacity .8 (Drawer.tsx:208) | |
//! | [`edge_ring`] (`kind="edge" .fx-ring`, `fx-slide` 2.4 s busy) | `.composer` ring 1.5 px at -1 px, opacity .75 / 1 focused (Composer.tsx:354) | |
//! | [`edge_breathe`] | `[data-phase='launching'] .topbar::after` (3787) | only while launching and *not* busy: `[data-busy] .topbar::after {animation:none}` (5628) wins otherwise; `.composer::before` is `display:none` and `.drawer::after` has no background, so only the top bar glow can breathe |
//! | [`sheen`] (`--sheen`: 2 radial glows, static) | `.topbar::before` (3563), `.composer::after` (3601), `.drawer::before` (3839, + `radial(90% 40% at 0 0, a1 24%)`; black-hole 4795) | `sheen-drift`/`ribbon-drift` are `animation:none` now (5622) |
//! | [`prism_line`] (`prism-scan` 4.5 s alternate) | `.slash-menu::before` (4092, top 2 px), `.modal-sheet-top::after` (5022, left/right 18 px) | Fast: paused (5511) |
//! | [`pill_glint`] (`.meta-pill::after` 520 ms translate) | `.meta-pill` hover/active (4127): mode, effort, model, icon, usage pills | |
//! | [`inset_highlight`] (`inset 0 1px 0 rgba(255,255,255,a)`) | `.meta-pill` (.14), `.slash-menu`/`.workspace-popover`/`.modal-sheet` (.2; light sheet .5), `.toast` (.22), `.permission-card` (.16), `.tui-key.key-agent` (.2) | |
//! | [`box_shadows`] | every `box-shadow` (e.g. `--shadow-card`, `.drawer-open` 12px 0 40px, `.agent-dot` 0 0 6px a2) | outer shadows are never drawn under the box (CSS) |
//! | [`gradient_border`] (`border-box` gradient under a padding-box fill) | `.toast` (`--agent-grad`, 1.5 px, 3094/4884), `.permission-card` (120deg warning, danger 60%, tone-search; 1.5 px; 2334/4870) | |
//! | [`spinner`] (`spin` .8 s) | `.spinner` (3044) | no TSX user yet; for native loading states |
//! | [`dot_pulse`] (`pulse` 1.2 s) | `.dot-pulse` (in-progress tool row, ChatView.tsx:184) | runs in Fast too (web) |
//! | [`typing_dots`] (`bounce` 1.1 s, delays .15/.3) | `.typing-dots` ("Thinking…", ChatView.tsx:350) | runs in Fast too |
//! | [`launch_ring`] (`launch-pulse` 1.4 s) | `.launch-ring` ("Launching model…", ChatView.tsx:344) | runs in Fast too |
//! | [`fx_pulse`] (`fx-pulse` 1.8 s, Full only) | `.step-in_progress .step-badge::after` (5685; 0 0 0 6px soft + 0 0 12px a2) | the old `glow` keyframe is `animation:none` (5674) |
//! | [`glow_warn`] (`glow-warn` 2 s) | `.permission-icon` (2358) | Fast: paused on frame 0 = no glow |
//! | [`presence`] [`Motion::Float`] (`float-in` 260 ms (.22,1.12,.36,1) + `[data-presence=exit]`) | `.slash-menu` (model + slash menus), `.workspace-popover`, `.permission-card`, `.usage-notice` (5169), `.modal-sheet` (enter) | exit: opacity 200 ms ease-in, translate 18 px 220 ms (.5,0,.75,0), scale .985 |
//! | [`presence`] [`Motion::FloatToast`] ((.22,1.18,.36,1)) | `.toast` (5032) | |
//! | [`presence`] [`Motion::Sheet`] | `.modal-backdrop` + `.modal-sheet` exit (5062: sheet sinks 36 px) | |
//! | [`presence`] [`Motion::Scrim`] (`scrim-in` 220 ms ease-out) | `.modal-backdrop`, `.drawer-backdrop`, `.workspace-popover-scrim` (5040) | |
//! | [`tween`] (`transition: … var(--ease)` 180 ms (.2,.7,.2,1)) | `.drawer` slide (`translateX(-100%)` -> 0, 475), hover/active colours everywhere | |
//! | [`crate::planet`] (`orbit-spin` 11 s/-2.3 s, `orbit-spin-rev` 7.5 s/-4.8 s, `moon-billboard-1/2`) | `.orbit-scene` home hero (ChatView.tsx:579) and `.orbit-scene-small` loading state (565) | Fast: reduced-motion angles (38deg / 214deg) |
//! | `Backdrop` (nebula canvas, `.app-shell::before` stars, `::after` arc) | whole screen | `crate::backdrop` |
//!
//! Dead keyframes (defined, never applied): `orbit`, `sheet-up`, `prism-sheet-in`; `toast-in`,
//! `prism-pop`, `prism-toast` (overridden by `float-in`, 5031-5037); `glow` (5674);
//! `edge-flow(-v)`, `sheen-drift`, `ribbon-drift`, `ring-flow` (replaced by the `fx-*` decor tiles:
//! `animation: none` 5622, `.composer::before {display:none}` 5594). [`ring_glint`] ports
//! `ring-flow` only for completeness: don't apply it.
//!
//! # Fast
//! `[data-effects='fast']` parks: `.topbar/.composer/.drawer` pseudo-elements, `.drawer`,
//! `.dir-picker`, `.ve-findbar`, `.step-badge`, `.permission-icon`, `.slash-menu::before`,
//! `.modal-sheet-top::after`, the drift of `.workspace-popover/.permission-card/.toast`, and
//! drops every `backdrop-filter`. `fx-*` decor motion and `fx-pulse` only exist under
//! `[data-effects='full']`. Status loops (spinner, dot pulse, typing dots, launch ring) keep
//! running in Fast (web), as do entry/exit animations. The planet uses its reduced-motion pose in
//! Fast (so Fast idle draws no frames). Blob drift is parked in Fast everywhere (user rule:
//! "Fast = decorative loops parked on their first frame").

pub mod notched;
pub mod selected_line;

pub use notched::{
    GuideFit, NotchedSurface, clip_shapes_to_bands, largest_clear_rect, toolbar_width, work_surface_fit,
    work_surface_notched,
};

use super::style::alpha;
use crate::orbit::config::ThemeMode;

/// Full animates decorations, Fast parks them, and None paints flat surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effects {
    #[default]
    Full,
    Fast,
    None,
}

pub fn flat(ctx: &Context) -> bool {
    Fx::mode(ctx) == Effects::None
}

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex};

use egui::emath::TSTransform;
use egui::{Color32, Context, Id, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureHandle, TextureId, TextureOptions, Vec2, pos2, vec2};

// ------------------------------------------------------------------------------------------
// Time
// ------------------------------------------------------------------------------------------

/// One frame's effects clock: the context time and the Full/Fast mode.
#[derive(Debug, Clone, Copy)]
pub struct Fx {
    pub time: f64,
    pub effects: Effects,
}

impl Fx {
    /// `ctx.input(|i| i.time)` and the user's mode.
    pub fn new(ctx: &Context, effects: Effects) -> Self {
        Self { time: ctx.input(|i| i.time), effects }
    }
    /// This frame's clock as installed by the app ([`Fx::install`]): use this in every surface,
    /// so the Full/Fast mode and the (screenshot-fixable) clock are the same everywhere.
    pub fn of(ctx: &Context) -> Self {
        ctx.data(|d| d.get_temp::<Fx>(egui::Id::unique("orbit-fx-frame")))
            .unwrap_or_else(|| Self::new(ctx, Effects::Full))
    }
    /// The Full/Fast mode installed for this run (Settings > Look).
    pub fn mode(ctx: &Context) -> Effects {
        Self::of(ctx).effects
    }
    /// Called by the app once per frame; `time` overrides the context clock (demo screenshots).
    pub fn install(ctx: &Context, effects: Effects, time: Option<f64>) {
        let fx = Self { time: time.unwrap_or_else(|| ctx.input(|i| i.time)), effects };
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique("orbit-fx-frame"), fx));
    }
    /// A fixed time (screenshots, tests).
    pub fn at(time: f64, effects: Effects) -> Self {
        Self { time, effects }
    }
    pub fn full(self) -> bool {
        self.effects == Effects::Full
    }
    /// Clock for decorative loops: real time in Full, 0 (= parked on the first frame) in Fast.
    pub fn deco(self) -> f64 {
        if self.full() { self.time } else { 0.0 }
    }
    /// Keeps frames coming while a decorative loop is on screen (Full only).
    pub fn animate(self, ctx: &Context) {
        if self.full() {
            request_anim_repaint(ctx, true);
        }
    }
}

/// Requests a repaint for an ongoing animation while avoiding wasted CPU/GPU work when the
/// window is minimized or unfocused.
///
/// * Minimized: skips repaint requests completely (resumes automatically on restore).
/// * Unfocused decorative animations: throttles to ~15 FPS so background tabs/windows don't
///   burn full refresh-rate GPU/CPU on lower-end PCs.
pub fn request_anim_repaint(ctx: &Context, decorative: bool) {
    let (minimized, focused) = ctx.input(|i| (i.viewport().minimized == Some(true), i.focused));
    if minimized {
        return;
    }
    if decorative && !focused {
        ctx.request_repaint_after(std::time::Duration::from_millis(66));
    } else {
        ctx.request_repaint();
    }
}

/// A CSS `cubic-bezier(x1, y1, x2, y2)` timing function.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ease(pub f32, pub f32, pub f32, pub f32);

impl Ease {
    pub const LINEAR: Ease = Ease(0.0, 0.0, 1.0, 1.0);
    pub const EASE: Ease = Ease(0.25, 0.1, 0.25, 1.0);
    pub const IN: Ease = Ease(0.42, 0.0, 1.0, 1.0);
    pub const OUT: Ease = Ease(0.0, 0.0, 0.58, 1.0);
    pub const IN_OUT: Ease = Ease(0.42, 0.0, 0.58, 1.0);
    /// `--ease` (180 ms): every hover/active/drawer transition.
    pub const STANDARD: Ease = Ease(0.2, 0.7, 0.2, 1.0);
    /// `float-in` on menus, popover, permission card, notices, sheet.
    pub const FLOAT: Ease = Ease(0.22, 1.12, 0.36, 1.0);
    /// `float-in` on the toast.
    pub const FLOAT_TOAST: Ease = Ease(0.22, 1.18, 0.36, 1.0);
    /// `[data-presence='exit']` translate.
    pub const SINK: Ease = Ease(0.5, 0.0, 0.75, 0.0);
    /// `.meta-pill::after` glint.
    pub const GLINT: Ease = Ease(0.22, 1.0, 0.36, 1.0);

    /// Output for input progress `x` (0..1); may overshoot for spring curves.
    pub fn y(self, x: f32) -> f32 {
        if x <= 0.0 {
            return 0.0;
        }
        if x >= 1.0 {
            return 1.0;
        }
        if self == Self::LINEAR {
            return x;
        }
        let b = |a1: f32, a2: f32, s: f32| {
            let u = 1.0 - s;
            3.0 * u * u * s * a1 + 3.0 * u * s * s * a2 + s * s * s
        };
        let db = |a1: f32, a2: f32, s: f32| {
            let u = 1.0 - s;
            3.0 * u * u * a1 + 6.0 * u * s * (a2 - a1) + 3.0 * s * s * (1.0 - a2)
        };
        // Newton, then bisection if the slope is flat
        let mut s = x;
        for _ in 0..8 {
            let err = b(self.0, self.2, s) - x;
            if err.abs() < 1e-5 {
                return b(self.1, self.3, s);
            }
            let d = db(self.0, self.2, s);
            if d.abs() < 1e-6 {
                break;
            }
            s = (s - err / d).clamp(0.0, 1.0);
        }
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        s = x;
        for _ in 0..30 {
            let v = b(self.0, self.2, s);
            if (v - x).abs() < 1e-5 {
                break;
            }
            if v < x { lo = s } else { hi = s }
            s = (lo + hi) / 2.0;
        }
        b(self.1, self.3, s)
    }
}

/// Directed progress (0..1, keyframe order) of `animation: dur delay infinite [alternate]`.
/// A negative CSS delay starts the loop part-way, like the web.
pub fn cycle(t: f64, dur: f32, delay: f32, alternate: bool) -> f32 {
    let x = (t - delay as f64) / dur as f64;
    let it = x.floor();
    let f = (x - it) as f32;
    if alternate && (it as i64).rem_euclid(2) == 1 { 1.0 - f } else { f }
}

/// Interpolates CSS keyframes (`(offset, values)`, sorted) at directed progress `p`, with the
/// animation's timing function applied per keyframe interval (CSS semantics).
pub fn keyframes<const N: usize>(p: f32, frames: &[(f32, [f32; N])], ease: Ease) -> [f32; N] {
    let p = p.clamp(0.0, 1.0);
    for w in frames.windows(2) {
        let ((a, va), (b, vb)) = (w[0], w[1]);
        if p <= b || b >= 1.0 {
            let k = if b > a { ease.y(((p - a) / (b - a)).clamp(0.0, 1.0)) } else { 1.0 };
            return std::array::from_fn(|i| va[i] + (vb[i] - va[i]) * k);
        }
    }
    frames.last().map(|f| f.1).unwrap_or([0.0; N])
}

// ------------------------------------------------------------------------------------------
// Colours and theme effect tokens
// ------------------------------------------------------------------------------------------

/// Linear blend of two premultiplied colours (CSS gradient interpolation, `color-mix`).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

/// `color-mix(in srgb, a p, b)` (p = 0..1).
pub fn color_mix(a: Color32, p: f32, b: Color32) -> Color32 {
    mix(b, a, p)
}

/// The `styles.css` effect tokens that change per theme (`--blob-*`, `--ribbon-*`, `--sheen`,
/// the drawer glow, star and arc opacity).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FxTheme {
    /// `--blob-a/b/c` (agent-1, agent-3, agent-2 strengths).
    pub blob: [f32; 3],
    /// `--ribbon-a/b/c` (agent-1, agent-3, agent-2 band strengths).
    pub ribbon: [f32; 3],
    /// `--sheen` glows (agent-1, agent-3); `None` = `--sheen: none` (Black Hole / Paper).
    pub sheen: Option<[f32; 2]>,
    /// `[data-theme='black-hole'] .drawer::before` (a dimmer, agent-2 corner glow).
    pub black_hole: bool,
    /// Light themes (light shadows on sheets/menus).
    pub light: bool,
    /// Aurora Light (`[data-theme='light-color']` shadows on composer, menu, drawer).
    pub light_color: bool,
    /// Paper (`ThemeMode::Laptop`): dotfiles warm parchment with crisp frames and warm amber shadow.
    pub paper: bool,
}

impl FxTheme {
    pub fn of(theme: ThemeMode) -> Self {
        let mut t = Self {
            blob: [0.18, 0.15, 0.11],
            ribbon: [0.22, 0.18, 0.15],
            sheen: Some([0.14, 0.12]),
            black_hole: false,
            light: !theme.is_dark(),
            light_color: theme == ThemeMode::LightColor,
            paper: theme == ThemeMode::Laptop,
        };
        match theme {
            ThemeMode::Dark => {}
            ThemeMode::Light => {
                t.blob = [0.19, 0.15, 0.12];
                t.ribbon = [0.20, 0.16, 0.14];
                // feColorMatrix 0.1 0.1 0.25, alpha 0.07
            }
            ThemeMode::LightColor => t.blob = [0.19, 0.15, 0.12],
            ThemeMode::BlackHole => {
                t.blob = [0.09, 0.07, 0.05];
                t.ribbon = [0.0; 3];
                t.sheen = None;
                t.black_hole = true;
            }
            ThemeMode::Slate => {
                t.blob = [0.13, 0.11, 0.08];
                t.ribbon = [0.09, 0.07, 0.06];
                t.sheen = Some([0.07, 0.06]);
            }
            // Paper (Chlebqowy/dotfiles Laptop): flat warm parchment, no neon blobs/ribbons/sheen.
            ThemeMode::Laptop => {
                t.blob = [0.0; 3];
                t.ribbon = [0.0; 3];
                t.sheen = None;
            }
            ThemeMode::Custom => {
                t.ribbon = [0.09, 0.07, 0.06];
                t.sheen = Some([0.07, 0.06]);
            }
        }
        t
    }
}

/// The `theme.css` surface tokens the effect recipes paint with. F1's full token set should
/// fill this; [`Tokens::resolve`] computes them from the theme formulas as a fallback.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tokens {
    pub agent: [Color32; 3],
    pub glass: Color32,
    pub glass_strong: Color32,
    /// `--glass-grad` (150deg) end colours.
    pub glass_grad: [Color32; 2],
    /// `--glass-strong-grad` (150deg) end colours.
    pub glass_strong_grad: [Color32; 2],
    /// Orbit mobile's `--surface`, `--surface-raised`, `--surface-hover`.
    pub surface: Color32,
    pub surface_raised: Color32,
    pub surface_hover: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub scrim: Color32,
    pub bg: Color32,
    pub warning: Color32,
    pub danger: Color32,
    pub tone_search: Color32,
    pub tone_edit_2: Color32,
    pub fx: FxTheme,
    /// Resolved shape, border, shadow, and trim profile for this theme + user overrides.
    pub shape: crate::ui::look::SurfaceStyle,
}

impl Tokens {
    /// The tokens of `theme` for the backdrop hues `bg` (`--bg-1..3`, Acrux: the sky's mesh)
    /// and the `agent` colours. Custom uses its own surface colour (`custom_surface`,
    /// `custom_bg`, `custom_text`; Orbit's defaults when `None`).
    pub fn resolve(theme: ThemeMode, bg: [Color32; 3], agent: [Color32; 3], custom: Option<(Color32, Color32, Color32)>) -> Self {
        let rgba = |r, g, b, a: f32| Color32::from_rgba_unmultiplied(r, g, b, (a * 255.0).round() as u8);
        let [b1, _, b3] = bg;
        let custom_text = custom.map_or(Color32::from_rgb(0xf3, 0xef, 0xfa), |(_, _, text)| text);
        let white = Color32::WHITE;
        let (glass, glass_strong, glass_grad, glass_strong_grad, border, border_strong, scrim, bg) = match theme {
            ThemeMode::Dark => (
                alpha(b1, 0.7),
                color_mix(b1, 0.9, rgba(8, 8, 20, 0.9)),
                [alpha(b1, 0.78), alpha(b3, 0.78)],
                [color_mix(b1, 0.94, Color32::BLACK), color_mix(b3, 0.94, Color32::BLACK)],
                rgba(150, 165, 255, 0.14),
                rgba(150, 165, 255, 0.28),
                rgba(3, 4, 12, 0.62),
                Color32::from_rgb(0x0b, 0x0d, 0x1c),
            ),
            ThemeMode::Light => (
                rgba(255, 255, 255, 0.72),
                rgba(250, 251, 255, 0.94),
                [color_mix(white, 0.72, b1), color_mix(white, 0.72, b3)],
                [color_mix(white, 0.86, b1), color_mix(white, 0.86, b3)],
                rgba(40, 50, 110, 0.13),
                rgba(40, 50, 110, 0.26),
                rgba(30, 34, 70, 0.4),
                Color32::from_rgb(0xec, 0xef, 0xfb),
            ),
            // Paper (Chlebqowy/dotfiles Laptop): #F3E6CA / #F3EADA translucent parchment,
            // #6f6b60 structural borders and #b25435 dark-accent active frames.
            ThemeMode::Laptop => (
                rgba(0xf3, 0xea, 0xda, 0.88),
                rgba(0xf3, 0xe6, 0xca, 0.95),
                [rgba(0xf3, 0xea, 0xda, 0.93), rgba(0xf3, 0xe6, 0xca, 0.93)],
                [rgba(0xf3, 0xea, 0xda, 0.96), rgba(0xec, 0xdf, 0xc4, 0.96)],
                rgba(0x6f, 0x6b, 0x60, 0.62),
                Color32::from_rgb(0xb2, 0x54, 0x35),
                rgba(0x28, 0x1e, 0x16, 0.46),
                Color32::from_rgb(0xf3, 0xe6, 0xca),
            ),
            ThemeMode::LightColor => (
                color_mix(b1, 0.68, rgba(255, 255, 255, 0.55)),
                color_mix(b1, 0.46, rgba(255, 255, 255, 0.88)),
                [color_mix(white, 0.48, b1), color_mix(white, 0.48, b3)],
                [color_mix(white, 0.68, b1), color_mix(white, 0.68, b3)],
                rgba(34, 46, 118, 0.16),
                rgba(34, 46, 118, 0.3),
                rgba(24, 30, 72, 0.36),
                Color32::from_rgb(0xd9, 0xe9, 0xff),
            ),
            ThemeMode::BlackHole => {
                let g = rgba(0, 0, 0, 0.94);
                let s = Color32::from_rgb(5, 5, 8);
                (g, s, [g, g], [s, s], rgba(255, 255, 255, 0.14), rgba(255, 255, 255, 0.28), rgba(0, 0, 0, 0.78), Color32::BLACK)
            }
            ThemeMode::Slate => {
                let g = rgba(38, 40, 45, 0.88);
                let s = Color32::from_rgb(0x26, 0x28, 0x2d);
                (g, s, [g, g], [s, s], rgba(145, 153, 170, 0.2), rgba(145, 153, 170, 0.36), rgba(3, 4, 12, 0.62), Color32::from_rgb(0x1f, 0x20, 0x23))
            }
            ThemeMode::Custom => {
                let (surface, cbg, _) = custom.unwrap_or((Color32::from_rgb(0x42, 0x3f, 0x50), Color32::from_rgb(0x32, 0x30, 0x3c), custom_text));
                let text = custom_text;
                (
                    alpha(surface, 0.86),
                    surface,
                    [alpha(surface, 0.92), alpha(cbg, 0.92)],
                    [surface, color_mix(surface, 0.82, cbg)],
                    alpha(text, 0.18),
                    alpha(text, 0.32),
                    rgba(3, 4, 12, 0.62),
                    cbg,
                )
            }
        };
        let (surface, surface_raised, surface_hover) = match theme {
            ThemeMode::Dark => (
                rgba(150, 165, 255, 0.055),
                rgba(150, 165, 255, 0.1),
                rgba(150, 165, 255, 0.16),
            ),
            ThemeMode::Light => (
                rgba(255, 255, 255, 0.62),
                rgba(255, 255, 255, 0.88),
                rgba(225, 230, 250, 0.95),
            ),
            ThemeMode::Laptop => (
                rgba(0xd8, 0xc1, 0xad, 0.32),
                rgba(0xf8, 0xf1, 0xe3, 0.92),
                rgba(0xd8, 0xc1, 0xad, 0.72),
            ),
            ThemeMode::LightColor => (
                rgba(255, 255, 255, 0.56),
                rgba(255, 255, 255, 0.82),
                rgba(255, 255, 255, 0.94),
            ),
            ThemeMode::BlackHole => (
                rgba(255, 255, 255, 0.045),
                Color32::from_rgb(0x0e, 0x0e, 0x14),
                Color32::from_rgb(0x17, 0x17, 0x21),
            ),
            ThemeMode::Slate => (
                rgba(153, 158, 171, 0.08),
                rgba(153, 158, 171, 0.14),
                rgba(153, 158, 171, 0.21),
            ),
            ThemeMode::Custom => {
                let text = custom_text;
                (alpha(text, 0.08), alpha(text, 0.14), alpha(text, 0.21))
            }
        };
        Self {
            agent,
            glass,
            glass_strong,
            glass_grad,
            glass_strong_grad,
            surface,
            surface_raised,
            surface_hover,
            border,
            border_strong,
            scrim,
            bg,
            warning: Color32::from_rgb(0xf0, 0xb5, 0x4a),
            danger: Color32::from_rgb(0xef, 0x7b, 0x6b),
            tone_search: Color32::from_rgb(0xb0, 0x8c, 0xff),
            tone_edit_2: Color32::from_rgb(0xf0, 0x8a, 0x5a),
            fx: FxTheme::of(theme),
            shape: crate::ui::look::SurfaceStyle::for_theme(theme),
        }
    }

    /// Applies the resolved [`crate::ui::look::SurfaceStyle`] (including user overrides for
    /// corners, surface finish, and border weight) onto these effect tokens.
    pub fn with_shape(mut self, shape: crate::ui::look::SurfaceStyle) -> Self {
        let g = shape.glass_strength.clamp(0.0, 1.5);
        if g <= 0.01 {
            self.fx.blob = [0.0; 3];
            self.fx.ribbon = [0.0; 3];
            self.fx.sheen = None;
        } else if (g - 1.0).abs() > 0.01 || self.fx.paper {
            // If a user explicitly enables Glass over Paper, restore subtle glass decorators.
            let base_blob = if self.fx.blob == [0.0; 3] { [0.14, 0.11, 0.08] } else { self.fx.blob };
            let base_ribbon = if self.fx.ribbon == [0.0; 3] { [0.14, 0.11, 0.09] } else { self.fx.ribbon };
            self.fx.blob = base_blob.map(|v| v * g);
            self.fx.ribbon = base_ribbon.map(|v| v * g);
            if self.fx.sheen.is_none() && !self.fx.black_hole {
                self.fx.sheen = Some([0.08 * g, 0.06 * g]);
            } else if let Some(s) = self.fx.sheen {
                self.fx.sheen = Some([s[0] * g, s[1] * g]);
            }
        }
        self.shape = shape;
        self
    }
}

// ------------------------------------------------------------------------------------------
// Geometry: rounded rects as convex polygons, clipping
// ------------------------------------------------------------------------------------------

/// Expanding an outline keeps square corners square.
pub(crate) fn grow_radius(r: f32, d: f32) -> f32 {
    if r > 0.0 { (r + d).max(0.0) } else { 0.0 }
}

/// Corner radii (CSS `border-radius`: top-left, top-right, bottom-right, bottom-left).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Corners {
    pub nw: f32,
    pub ne: f32,
    pub se: f32,
    pub sw: f32,
}

impl From<f32> for Corners {
    fn from(r: f32) -> Self {
        Self { nw: r, ne: r, se: r, sw: r }
    }
}

impl Corners {
    /// Only the top corners rounded (`.modal-sheet`: 22px 22px 0 0).
    pub fn top(r: f32) -> Self {
        Self { nw: r, ne: r, se: 0.0, sw: 0.0 }
    }
    /// Radii grown (or shrunk) by `d`, never below 0 (offset outlines, padding boxes).
    pub fn grow(self, d: f32) -> Self {
        let f = |r| grow_radius(r, d);
        Self { nw: f(self.nw), ne: f(self.ne), se: f(self.se), sw: f(self.sw) }
    }
    fn fit(self, rect: Rect) -> Self {
        let m = (rect.width().min(rect.height()) / 2.0).max(0.0);
        Self { nw: self.nw.min(m), ne: self.ne.min(m), se: self.se.min(m), sw: self.sw.min(m) }
    }
    fn uniform(self) -> Option<f32> {
        (self.nw == self.ne && self.ne == self.se && self.se == self.sw).then_some(self.nw)
    }
}

/// Points per corner arc, and per-edge subdivisions (horizontal, vertical edges), chosen once
/// per shape so every offset outline of it has the same vertex layout.
#[derive(Debug, Clone, Copy)]
struct Topo {
    seg: usize,
    div: [usize; 2],
    /// Whether each corner (nw, ne, se, sw) has non-zero radius; square corners emit 1 vertex
    /// instead of `seg + 1` duplicate vertices while keeping all offset outlines aligned.
    rounded: [bool; 4],
}

impl Topo {
    fn of_capped(rect: Rect, corners: Corners, edge_step: f32, max_div: usize, max_seg: usize) -> Self {
        let c = corners.fit(rect);
        let r = c.nw.max(c.ne).max(c.se).max(c.sw);
        let seg = if r <= 0.001 { 1 } else { ((r.sqrt() * 1.4).ceil() as usize).clamp(3, max_seg) };
        let d = |len: f32| if edge_step.is_finite() { ((len / edge_step).ceil() as usize).clamp(1, max_div) } else { 1 };
        Self {
            seg,
            div: [d(rect.width()), d(rect.height())],
            rounded: [c.nw > 0.001, c.ne > 0.001, c.se > 0.001, c.sw > 0.001],
        }
    }

    fn of(rect: Rect, corners: Corners, edge_step: f32) -> Self {
        Self::of_capped(rect, corners, edge_step, 16, 8)
    }

    fn of_shadow(rect: Rect, corners: Corners, blur: f32, fast: bool) -> Self {
        let edge_step = if fast {
            140.0
        } else if blur > 0.5 {
            96.0
        } else {
            64.0
        };
        let max_div = if fast { 3 } else { 6 };
        let max_seg = if fast { 5 } else if blur > 2.0 { 6 } else { 8 };
        Self::of_capped(rect, corners, edge_step, max_div, max_seg)
    }
}

/// The outline of `rect` with `corners`, clockwise from the top-left arc, with `topo`'s layout.
fn outline(rect: Rect, corners: Corners, topo: Topo) -> Vec<Pos2> {
    let c = corners.fit(rect);
    let arcs = [
        (pos2(rect.left() + c.nw, rect.top() + c.nw), c.nw, 180.0f32),
        (pos2(rect.right() - c.ne, rect.top() + c.ne), c.ne, 270.0),
        (pos2(rect.right() - c.se, rect.bottom() - c.se), c.se, 0.0),
        (pos2(rect.left() + c.sw, rect.bottom() - c.sw), c.sw, 90.0),
    ];
    let arc_pts: usize = topo.rounded.iter().map(|&rd| if rd { topo.seg + 1 } else { 1 }).sum();
    let mut pts = Vec::with_capacity(arc_pts + 2 * (topo.div[0] + topo.div[1]));
    for (i, &(centre, r, start)) in arcs.iter().enumerate() {
        if topo.rounded[i] {
            for k in 0..=topo.seg {
                let a = (start + 90.0 * k as f32 / topo.seg as f32).to_radians();
                pts.push(centre + vec2(a.cos(), a.sin()) * r);
            }
        } else {
            pts.push(centre);
        }
        let end = *pts.last().unwrap_or(&centre);
        let (nc, nr, ns) = arcs[(i + 1) % 4];
        let next = if topo.rounded[(i + 1) % 4] {
            let na = ns.to_radians();
            nc + vec2(na.cos(), na.sin()) * nr
        } else {
            nc
        };
        let div = topo.div[i % 2];
        for j in 1..div {
            pts.push(end + (next - end) * (j as f32 / div as f32));
        }
    }
    pts
}

/// The convex polygon of a rounded rectangle (for clipping and custom fills).
pub fn rrect_path(rect: Rect, corners: impl Into<Corners>) -> Vec<Pos2> {
    let corners = corners.into();
    let mut pts = outline(rect, corners, Topo::of(rect, corners, f32::INFINITY));
    pts.dedup_by(|a, b| (*a - *b).length_sq() < 1e-6);
    pts
}

/// Keeps the part of convex `poly` where `n·p <= c` (Sutherland-Hodgman).
fn clip_half(poly: &[Pos2], n: Vec2, c: f32) -> Vec<Pos2> {
    let mut out = Vec::with_capacity(poly.len() + 2);
    let Some(&last) = poly.last() else { return out };
    let mut prev = last;
    let mut prev_in = n.dot(prev.to_vec2()) <= c;
    for &p in poly {
        let inside = n.dot(p.to_vec2()) <= c;
        if inside != prev_in {
            let (dp, dq) = (n.dot(prev.to_vec2()) - c, n.dot(p.to_vec2()) - c);
            let t = dp / (dp - dq);
            out.push(prev + (p - prev) * t);
        }
        if inside {
            out.push(p);
        }
        prev = p;
        prev_in = inside;
    }
    out
}

/// Convex `poly` clipped to `rect`.
pub fn clip_to_rect(poly: &[Pos2], rect: Rect) -> Vec<Pos2> {
    let mut p = clip_half(poly, vec2(-1.0, 0.0), -rect.left());
    p = clip_half(&p, vec2(1.0, 0.0), rect.right());
    p = clip_half(&p, vec2(0.0, -1.0), -rect.top());
    clip_half(&p, vec2(0.0, 1.0), rect.bottom())
}

fn fan(mesh: &mut Mesh, poly: &[Pos2], colour: impl Fn(Pos2) -> Color32) {
    if poly.len() < 3 {
        return;
    }
    let base = mesh.vertices.len() as u32;
    for &p in poly {
        mesh.colored_vertex(p, colour(p));
    }
    for i in 1..poly.len() as u32 - 1 {
        mesh.add_triangle(base, base + i, base + i + 1);
    }
}

fn feather(painter: &Painter) -> f32 {
    1.0 / painter.ctx().pixels_per_point().max(0.5)
}

// ------------------------------------------------------------------------------------------
// Gradients
// ------------------------------------------------------------------------------------------

/// A CSS `linear-gradient(angle, stops)` over `area` (the background positioning area: the
/// element box, or an oversized decor canvas). Stops are (position 0..1, colour), sorted;
/// positions may lie outside 0..1.
#[derive(Debug, Clone, Copy)]
pub struct Linear<'a> {
    pub area: Rect,
    pub angle: f32,
    pub stops: &'a [(f32, Color32)],
}

impl Linear<'_> {
    /// (direction / gradient-line length, offset) so that `t(p) = p·d - k`.
    fn line(&self) -> (Vec2, f32) {
        let a = self.angle.to_radians();
        let dir = vec2(a.sin(), -a.cos());
        let len = (self.area.width() * dir.x).abs() + (self.area.height() * dir.y).abs();
        let d = dir / len.max(1e-3);
        (d, d.dot(self.area.center().to_vec2()) - 0.5)
    }
    /// Position along the gradient line (0 at the start, 1 at the end).
    pub fn t(&self, p: Pos2) -> f32 {
        let (d, k) = self.line();
        d.dot(p.to_vec2()) - k
    }
    /// Colour at gradient position `t`.
    pub fn at(&self, t: f32) -> Color32 {
        let s = self.stops;
        let Some(first) = s.first() else { return Color32::TRANSPARENT };
        if t <= first.0 {
            return first.1;
        }
        for w in s.windows(2) {
            if t <= w[1].0 {
                let span = w[1].0 - w[0].0;
                return if span <= 1e-6 { w[1].1 } else { mix(w[0].1, w[1].1, (t - w[0].0) / span) };
            }
        }
        s.last().map_or(Color32::TRANSPARENT, |l| l.1)
    }
    /// Adds convex `poly` filled with this gradient to `mesh` (exact: sliced at every stop).
    pub fn fill(&self, mesh: &mut Mesh, poly: &[Pos2]) {
        if poly.len() < 3 {
            return;
        }
        let (d, k) = self.line();
        let col = |p: Pos2| self.at(d.dot(p.to_vec2()) - k);
        let (mut t_min, mut t_max) = (f32::INFINITY, f32::NEG_INFINITY);
        for &p in poly {
            let t = d.dot(p.to_vec2()) - k;
            t_min = t_min.min(t);
            t_max = t_max.max(t);
        }
        // Fast path: if no stop falls strictly inside the polygon's projection range (always true
        // for 2-stop 0..1 gradients), the gradient is purely affine across `poly` — no clipping.
        let has_interior_cut = self.stops.iter().any(|s| s.0 > t_min + 1e-5 && s.0 < t_max - 1e-5);
        if !has_interior_cut {
            if self.at(t_min).a() == 0 && self.at(t_max).a() == 0 {
                return;
            }
            fan(mesh, poly, col);
            return;
        }
        let mut cuts: Vec<f32> = self
            .stops
            .iter()
            .map(|s| s.0)
            .filter(|&t| t > t_min + 1e-5 && t < t_max - 1e-5)
            .collect();
        cuts.dedup();
        // bands: (-inf, c0], [c0, c1], ..., [cn, inf)
        for i in 0..=cuts.len() {
            let lo = if i == 0 { None } else { Some(cuts[i - 1]) };
            let hi = cuts.get(i).copied();
            let (ca, cb) = (
                lo.map_or_else(|| self.at(t_min), |t| self.at(t)),
                hi.map_or_else(|| self.at(t_max), |t| self.at(t)),
            );
            if ca.a() == 0 && cb.a() == 0 {
                continue;
            }
            let mut p = poly.to_vec();
            if let Some(lo) = lo {
                p = clip_half(&p, -d, -(lo + k));
            }
            if let Some(hi) = hi {
                p = clip_half(&p, d, hi + k);
            }
            fan(mesh, &p, col);
        }
    }
}

fn corners_to_egui(corners: Corners) -> egui::CornerRadius {
    egui::CornerRadius {
        nw: corners.nw.round().clamp(0.0, 255.0) as u8,
        ne: corners.ne.round().clamp(0.0, 255.0) as u8,
        se: corners.se.round().clamp(0.0, 255.0) as u8,
        sw: corners.sw.round().clamp(0.0, 255.0) as u8,
    }
}

/// How a shape is filled.
#[derive(Debug, Clone, Copy)]
pub enum Fill<'a> {
    Solid(Color32),
    /// `linear-gradient(angle, stops)` over the shape's own box.
    Linear(f32, &'a [(f32, Color32)]),
}

/// Fills a rounded rect with `fill`, anti-aliased (1 physical pixel feather like egui's own).
pub fn fill_rrect(painter: &Painter, rect: Rect, corners: impl Into<Corners>, fill: Fill<'_>) {
    if !rect.expand(2.0).intersects(painter.clip_rect()) {
        return;
    }
    let corners = corners.into();
    let fill = match fill {
        Fill::Linear(angle, stops) if flat(painter.ctx()) => Fill::Solid(Linear { area: rect, angle, stops }.at(0.5)),
        Fill::Linear(_, stops) if stops.len() == 1 || (stops.len() == 2 && stops[0].1 == stops[1].1) => {
            Fill::Solid(stops[0].1)
        }
        fill => fill,
    };
    match fill {
        Fill::Solid(c) => {
            if c.a() == 0 {
                return;
            }
            if let Some(r) = corners.uniform() {
                painter.rect_filled(rect, r, c);
            } else {
                painter.rect_filled(rect, corners_to_egui(corners), c);
            }
        }
        Fill::Linear(angle, stops) => {
            let lin = Linear { area: rect, angle, stops };
            let (d, k) = lin.line();
            let f = feather(painter);
            // A 2-stop 0..1 gradient is strictly affine along straight edges: no edge subdivision needed.
            let has_interior = stops.iter().any(|s| s.0 > 0.001 && s.0 < 0.999);
            let topo = Topo::of(rect, corners, if has_interior { 32.0 } else { f32::INFINITY });
            let inner_rect = rect.shrink(f / 2.0);
            let inner = outline(inner_rect, corners.grow(-f / 2.0), topo);
            let outer = outline(rect.expand(f / 2.0), corners.grow(f / 2.0), topo);
            let mut mesh = Mesh::default();
            mesh.vertices.reserve(inner.len() * 3);
            mesh.indices.reserve(inner.len() * 9);
            lin.fill(&mut mesh, &inner);
            strip(&mut mesh, &inner, &outer, |p, outside| {
                if outside { Color32::TRANSPARENT } else { lin.at(d.dot(p.to_vec2()) - k) }
            });
            painter.add(Shape::mesh(mesh));
        }
    }
}

/// A closed quad strip between two outlines with the same layout.
fn strip(mesh: &mut Mesh, inner: &[Pos2], outer: &[Pos2], colour: impl Fn(Pos2, bool) -> Color32) {
    let n = inner.len().min(outer.len()) as u32;
    if n < 2 {
        return;
    }
    let base = mesh.vertices.len() as u32;
    for i in 0..n as usize {
        mesh.colored_vertex(inner[i], colour(inner[i], false));
        mesh.colored_vertex(outer[i], colour(outer[i], true));
    }
    for i in 0..n {
        let j = (i + 1) % n;
        let (a, b, c, d) = (base + 2 * i, base + 2 * i + 1, base + 2 * j, base + 2 * j + 1);
        mesh.add_triangle(a, b, d);
        mesh.add_triangle(a, d, c);
    }
}

/// A border ring of `width` inside `rect`'s edge, coloured by `colour(p)`, anti-aliased on both
/// sides. Used for gradient borders and the composer's flowing ring.
pub fn ring(painter: &Painter, rect: Rect, corners: impl Into<Corners>, width: f32, colour: impl Fn(Pos2) -> Color32) {
    ring_with_step(painter, rect, corners, width, 48.0, colour);
}

fn ring_mesh_with_step(
    rect: Rect,
    corners: Corners,
    width: f32,
    edge_step: f32,
    f: f32,
    colour: impl Fn(Pos2) -> Color32,
) -> Option<Mesh> {
    let topo = Topo::of(rect, corners, edge_step);
    let path = |d: f32| outline(rect.expand(d), corners.grow(d), topo);
    let (o2, o1, i1, i2) = (path(f / 2.0), path(-f / 2.0), path(-width + f / 2.0), path(-width - f / 2.0));
    let n = o2.len().min(o1.len()).min(i1.len()).min(i2.len());
    if n < 2 {
        return None;
    }
    let mut mesh = Mesh::default();
    mesh.vertices.reserve(4 * n);
    mesh.indices.reserve(18 * n);
    let base = mesh.vertices.len() as u32;
    for i in 0..n {
        let c_o1 = colour(o1[i]);
        let c_i1 = colour(i1[i]);
        mesh.colored_vertex(o2[i], Color32::TRANSPARENT);
        mesh.colored_vertex(o1[i], c_o1);
        mesh.colored_vertex(i1[i], c_i1);
        mesh.colored_vertex(i2[i], Color32::TRANSPARENT);
    }
    let nu = n as u32;
    for i in 0..nu {
        let j = (i + 1) % nu;
        for band in 0..3u32 {
            let a = base + 4 * i + band;
            let b = a + 1;
            let c = base + 4 * j + band;
            let d = c + 1;
            mesh.add_triangle(a, b, d);
            mesh.add_triangle(a, d, c);
        }
    }
    Some(mesh)
}

fn ring_with_step(
    painter: &Painter,
    rect: Rect,
    corners: impl Into<Corners>,
    width: f32,
    edge_step: f32,
    colour: impl Fn(Pos2) -> Color32,
) {
    let f = feather(painter);
    if !rect.expand(f + 1.0).intersects(painter.clip_rect()) {
        return;
    }
    if let Some(mesh) = ring_mesh_with_step(rect, corners.into(), width, edge_step, f, colour) {
        painter.add(Shape::mesh(mesh));
    }
}

fn cached_ring(
    painter: &Painter,
    rect: Rect,
    corners: Corners,
    width: f32,
    edge_step: f32,
    key: u64,
    colour: impl Fn(Pos2) -> Color32,
) {
    let f = feather(painter);
    if !rect.expand(f + 1.0).intersects(painter.clip_rect()) {
        return;
    }
    let cache = painter.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<MeshCache>(Id::unique("acrux-fx-ring-cache"))
            .clone()
    });
    if let Some(hit) = cache.0.lock().unwrap_or_else(|e| e.into_inner()).get(&key).cloned() {
        painter.add(Shape::Mesh(hit));
        return;
    }
    if let Some(mesh) = ring_mesh_with_step(rect, corners, width, edge_step, f, colour) {
        let arc = Arc::new(mesh);
        let mut map = cache.0.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() >= 16 {
            map.clear();
        }
        map.insert(key, arc.clone());
        painter.add(Shape::Mesh(arc));
    }
}

/// `background: linear-gradient(fill) padding-box, <gradient> border-box` with a transparent
/// border of `width`: the gradient shows as the border (`.toast`, `.permission-card`).
pub fn gradient_border(painter: &Painter, rect: Rect, corners: impl Into<Corners>, width: f32, angle: f32, stops: &[(f32, Color32)]) {
    let corners = corners.into();
    if flat(painter.ctx()) {
        let color = Linear { area: rect, angle, stops }.at(0.5);
        painter.rect_stroke(rect, corners_to_egui(corners), Stroke::new(width, color), egui::StrokeKind::Inside);
        return;
    }
    let lin = Linear { area: rect, angle, stops };
    let (d, k) = lin.line();
    let has_interior = stops.iter().any(|s| s.0 > 0.001 && s.0 < 0.999);
    let step = if has_interior { 36.0 } else { f32::INFINITY };
    ring_with_step(painter, rect, corners, width, step, |p| lin.at(d.dot(p.to_vec2()) - k));
}

// ------------------------------------------------------------------------------------------
// Textures (made once per context)
// ------------------------------------------------------------------------------------------

const CONE_TEX: usize = 128;
/// The cone's unit radius in texture space (keeps the border texels transparent).
const CONE_R: f32 = 0.45;

fn cone_texture(ctx: &Context) -> TextureHandle {
    let id = Id::unique("orbit-fx-cone");
    if let Some(t) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return t;
    }
    // cone: alpha = 1 - r inside the unit circle (a 2-stop radial gradient to transparent)
    let n = CONE_TEX;
    let mut px = Vec::with_capacity(n * n);
    for j in 0..n {
        for i in 0..n {
            let (u, v) = ((i as f32 + 0.5) / n as f32 - 0.5, (j as f32 + 0.5) / n as f32 - 0.5);
            let r = (u * u + v * v).sqrt() / CONE_R;
            let a = ((1.0 - r).max(0.0) * 255.0).round() as u8;
            px.push(Color32::from_white_alpha(a));
        }
    }
    let cone = ctx.load_texture("orbit-fx-cone", egui::ColorImage::new([n, n], px), TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, cone.clone()));
    cone
}

/// A 2-stop `radial-gradient(rx ry at cx cy, colour, transparent stop)`: `centre`, `radii` to
/// the transparent stop, `colour` at the centre.
#[derive(Debug, Clone, Copy)]
pub struct Cone {
    pub centre: Pos2,
    pub radii: Vec2,
    pub colour: Color32,
}

impl Cone {
    /// From CSS percentages of the gradient image `image`: `radial-gradient(size.x% size.y% at
    /// at.x% at.y%, colour, transparent stop%)`.
    pub fn css(image: Rect, size: Vec2, at: Vec2, colour: Color32, stop: f32) -> Self {
        Self {
            centre: image.min + vec2(at.x * image.width(), at.y * image.height()),
            radii: vec2(size.x * image.width(), size.y * image.height()) * stop,
            colour,
        }
    }
    fn bounds(&self) -> Rect {
        Rect::from_center_size(self.centre, self.radii * 2.0)
    }
}

/// Paints `cones` (bottom first) inside convex `clip`.
pub fn fill_cones(painter: &Painter, clip: &[Pos2], cones: &[Cone]) {
    if flat(painter.ctx()) {
        return;
    }
    if clip.len() < 3 || cones.is_empty() {
        return;
    }
    let clip_bbox = Rect::from_points(clip);
    let texture = cone_texture(painter.ctx());
    let mut mesh = Mesh::with_texture(texture.id());
    for cone in cones {
        if cone.colour.a() == 0 || cone.radii.x <= 0.0 || cone.radii.y <= 0.0 {
            continue;
        }
        let bounds = cone.bounds();
        if !bounds.intersects(clip_bbox) {
            continue;
        }
        let clipped_buf;
        let poly: &[Pos2] = if bounds.contains_rect(clip_bbox) {
            clip
        } else {
            clipped_buf = clip_to_rect(clip, bounds);
            &clipped_buf
        };
        if poly.len() < 3 {
            continue;
        }
        let base = mesh.vertices.len() as u32;
        for &p in poly {
            let q = (p - cone.centre) / cone.radii * CONE_R;
            mesh.vertices.push(egui::epaint::Vertex { pos: p, uv: pos2(0.5 + q.x, 0.5 + q.y), color: cone.colour });
        }
        for i in 1..poly.len() as u32 - 1 {
            mesh.add_triangle(base, base + i, base + i + 1);
        }
    }
    if !mesh.is_empty() {
        painter.add(Shape::mesh(mesh));
    }
}

// ------------------------------------------------------------------------------------------
// Shadows and glows
// ------------------------------------------------------------------------------------------

/// A CSS outer `box-shadow: x y blur spread colour`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxShadow {
    pub offset: Vec2,
    pub blur: f32,
    pub spread: f32,
    pub colour: Color32,
}

impl BoxShadow {
    pub const fn new(x: f32, y: f32, blur: f32, spread: f32, colour: Color32) -> Self {
        Self { offset: vec2(x, y), blur, spread, colour }
    }
}

/// erf (Abramowitz-Stegun 7.1.26, |error| < 1.5e-7).
fn erf(x: f32) -> f32 {
    let s = x.signum();
    let x = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * x);
    let y = 1.0 - (((((1.061_405_4 * t - 1.453_152_1) * t) + 1.421_413_8) * t - 0.284_496_74) * t + 0.254_829_6) * t * (-x * x).exp();
    s * y
}

/// Gaussian CDF.
fn phi(x: f32) -> f32 {
    0.5 * (1.0 + erf(x * std::f32::consts::FRAC_1_SQRT_2))
}

/// Signed distance from `p` to a rounded rect (negative inside).
pub fn sd_rrect(p: Pos2, rect: Rect, corners: Corners) -> f32 {
    let c = corners.fit(rect);
    let q = p - rect.center();
    let h = rect.size() / 2.0;
    let r = match (q.x < 0.0, q.y < 0.0) {
        (true, true) => c.nw,
        (false, true) => c.ne,
        (false, false) => c.se,
        (true, false) => c.sw,
    };
    let d = vec2(q.x.abs() - h.x + r, q.y.abs() - h.y + r);
    vec2(d.x.max(0.0), d.y.max(0.0)).length() + d.x.max(d.y).min(0.0) - r
}

/// Coverage (0..1) of a rounded rect blurred with a Gaussian of `sigma` at `p`: the exact
/// separable result for the box, rounded corners from the distance field.
fn blurred(p: Pos2, rect: Rect, corners: Corners, sigma: f32) -> f32 {
    if sigma < 0.05 {
        return if sd_rrect(p, rect, corners) <= 0.0 { 1.0 } else { 0.0 };
    }
    let ax = phi((rect.right() - p.x) / sigma) - phi((rect.left() - p.x) / sigma);
    let ay = phi((rect.bottom() - p.y) / sigma) - phi((rect.top() - p.y) / sigma);
    (ax * ay).min(phi(-sd_rrect(p, rect, corners) / sigma))
}

#[derive(Clone, Default)]
struct MeshCache(Arc<Mutex<HashMap<u64, Arc<Mesh>>>>);

/// Paints outer box-shadows of a rounded rect (CSS order: the first one is on top). Like CSS,
/// nothing is drawn inside the box, so translucent glass never shows its shadow.
pub fn box_shadows(painter: &Painter, rect: Rect, corners: impl Into<Corners>, shadows: &[BoxShadow]) {
    if flat(painter.ctx()) || shadows.is_empty() {
        return;
    }
    let clip = painter.clip_rect();
    let f = feather(painter);
    let corners = corners.into();
    let any_visible = shadows.iter().any(|s| {
        s.colour.a() > 0 && {
            let reach = s.offset.length() + s.spread.max(0.0) + 1.5 * s.blur + f;
            reach > 0.0 && rect.expand(reach).intersects(clip)
        }
    });
    if !any_visible {
        return;
    }
    let fast = !Fx::of(painter.ctx()).full();
    let mut h = DefaultHasher::new();
    (
        rect.min.x.to_bits(),
        rect.min.y.to_bits(),
        rect.max.x.to_bits(),
        rect.max.y.to_bits(),
        corners.nw.to_bits(),
        corners.ne.to_bits(),
        corners.se.to_bits(),
        corners.sw.to_bits(),
        f.to_bits(),
        fast,
    )
        .hash(&mut h);
    for s in shadows {
        (s.offset.x.to_bits(), s.offset.y.to_bits(), s.blur.to_bits(), s.spread.to_bits(), s.colour).hash(&mut h);
    }
    let key = h.finish();
    let cache = painter.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<MeshCache>(Id::unique("acrux-fx-shadow-cache"))
            .clone()
    });
    if let Some(hit) = cache.0.lock().unwrap_or_else(|e| e.into_inner()).get(&key).cloned() {
        if !hit.is_empty() {
            painter.add(Shape::Mesh(hit));
        }
        return;
    }

    let mut mesh = Mesh::default();
    for s in shadows.iter().rev() {
        let reach = s.offset.length() + s.spread.max(0.0) + 1.5 * s.blur + f;
        if reach > 0.0 {
            shadow_mesh_mode(&mut mesh, rect, corners, s, f, fast);
        }
    }
    let arc = Arc::new(mesh);
    {
        let mut map = cache.0.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() >= 64 {
            map.clear();
        }
        map.insert(key, arc.clone());
    }
    if !arc.is_empty() {
        painter.add(Shape::Mesh(arc));
    }
}

#[cfg(test)]
fn shadow_mesh(mesh: &mut Mesh, rect: Rect, corners: Corners, s: &BoxShadow, f: f32) {
    shadow_mesh_mode(mesh, rect, corners, s, f, false);
}

fn shadow_mesh_mode(mesh: &mut Mesh, rect: Rect, corners: Corners, s: &BoxShadow, f: f32, fast: bool) {
    if s.colour.a() == 0 {
        return;
    }
    let srect = rect.translate(s.offset).expand(s.spread);
    let scorners = corners.grow(s.spread);
    let sigma = s.blur / 2.0;
    let reach = s.offset.length() + s.spread.max(0.0) + 1.5 * s.blur + f;
    if reach <= 0.0 {
        return;
    }
    let topo = Topo::of_shadow(rect, corners, s.blur, fast);
    let mut dists = Vec::with_capacity(8);
    dists.push(0.0f32);
    if sigma < 0.05 && s.offset == Vec2::ZERO {
        // crisp spread ring (`0 0 0 6px soft`): edge at `spread`, 1 px feather
        dists.extend([(s.spread - f / 2.0).max(0.0), s.spread + f / 2.0]);
    } else if fast {
        // Fast mode: 4 smooth rings stay 100% outside translucent glass with ~40% fewer vertices.
        dists.extend([reach * 0.25, reach * 0.58, reach]);
    } else {
        let mut d = (sigma * 0.25).clamp(0.75, 6.0).min(reach);
        while d < reach {
            dists.push(d);
            d = (d * 2.35).max(d + (sigma * 0.25).max(2.0));
        }
        dists.push(reach);
    }
    let col = |p: Pos2| {
        let a = if sigma < 0.05 {
            let sd = sd_rrect(p, srect, scorners);
            (0.5 - sd / f).clamp(0.0, 1.0)
        } else {
            blurred(p, srect, scorners, sigma)
        };
        s.colour.gamma_multiply(a)
    };
    // Emit each ring's vertices ONCE and connect adjacent rings with index triangles (2x fewer
    // vertices and Gaussian CDF evaluations than emitting separate quad strips per ring pair).
    let rings: Vec<Vec<Pos2>> = dists.iter().map(|&d| outline(rect.expand(d), corners.grow(d), topo)).collect();
    let Some(n) = rings.iter().map(Vec::len).min() else { return };
    if n < 2 || rings.len() < 2 {
        return;
    }
    let base = mesh.vertices.len() as u32;
    mesh.vertices.reserve(rings.len() * n);
    mesh.indices.reserve((rings.len() - 1) * n * 6);
    for ring_pts in &rings {
        for &p in &ring_pts[..n] {
            mesh.colored_vertex(p, col(p));
        }
    }
    let nu = n as u32;
    for r in 0..(rings.len() as u32 - 1) {
        let r0 = base + r * nu;
        let r1 = r0 + nu;
        for i in 0..nu {
            let j = (i + 1) % nu;
            mesh.add_triangle(r0 + i, r1 + i, r1 + j);
            mesh.add_triangle(r0 + i, r1 + j, r0 + j);
        }
    }
}

/// `box-shadow: inset 0 <y>px 0 colour` (the glass top highlight): a band `y` tall following
/// the top contour of the (padding) box.
pub fn inset_highlight(painter: &Painter, rect: Rect, corners: impl Into<Corners>, y: f32, colour: Color32) {
    if flat(painter.ctx()) || colour.a() == 0 || !rect.intersects(painter.clip_rect()) {
        return;
    }
    let corners: Corners = corners.into();
    let topo = Topo::of(rect, corners, f32::INFINITY);
    let path = outline(rect, corners, topo);
    // top half: the first two corner arcs and the top edge
    let n = (if topo.rounded[0] { topo.seg + 1 } else { 1 })
        + (if topo.rounded[1] { topo.seg + 1 } else { 1 })
        + topo.div[0]
        - 1;
    let mut mesh = Mesh::default();
    let count = n.min(path.len());
    mesh.vertices.reserve(count * 2);
    mesh.indices.reserve(count.saturating_sub(1) * 6);
    let base = mesh.vertices.len() as u32;
    for &p in &path[..count] {
        let inner = pos2(p.x, (p.y + y).min(rect.bottom()));
        // stay inside the box: at the rounded sides the band hugs the arc
        mesh.colored_vertex(p, colour);
        mesh.colored_vertex(inner, colour);
    }
    for i in 0..(count as u32).saturating_sub(1) {
        let (a, b, c, d) = (base + 2 * i, base + 2 * i + 1, base + 2 * i + 2, base + 2 * i + 3);
        mesh.add_triangle(a, b, d);
        mesh.add_triangle(a, d, c);
    }
    painter.add(Shape::mesh(mesh));
}

/// A soft round glow (`box-shadow: 0 0 blur colour` on a circle of `radius`), outside only.
pub fn glow_circle(painter: &Painter, centre: Pos2, radius: f32, blur: f32, colour: Color32) {
    if flat(painter.ctx()) {
        return;
    }
    let f = feather(painter);
    let reach = radius + 1.5 * blur + f;
    if !Rect::from_center_size(centre, Vec2::splat(reach * 2.0)).intersects(painter.clip_rect()) {
        return;
    }
    let mut mesh = Mesh::default();
    glow_circle_mesh(&mut mesh, centre, radius, blur, colour, f);
    if !mesh.is_empty() {
        painter.add(Shape::mesh(mesh));
    }
}

/// [`glow_circle`] into a mesh (for callers that batch and depth-sort, like the planet).
/// Exploits radial symmetry: evaluates the Gaussian CDF once per ring instead of per vertex.
pub(crate) fn glow_circle_mesh(mesh: &mut Mesh, centre: Pos2, radius: f32, blur: f32, colour: Color32, feather: f32) {
    if colour.a() == 0 {
        return;
    }
    let reach = 1.5 * blur + feather;
    if reach <= 0.0 {
        return;
    }
    let sigma = blur / 2.0;
    let rect = Rect::from_center_size(centre, Vec2::splat(radius * 2.0));
    let corners = Corners::from(radius);
    let dists = [0.0f32, 0.22 * reach, 0.48 * reach, 0.76 * reach, reach];
    let n = ((radius.sqrt() * 4.5).ceil() as usize).clamp(14, 24);
    let dirs: Vec<Vec2> = (0..n)
        .map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            vec2(a.cos(), a.sin())
        })
        .collect();
    let base = mesh.vertices.len() as u32;
    mesh.vertices.reserve(dists.len() * n);
    mesh.indices.reserve((dists.len() - 1) * n * 6);
    for &d in &dists {
        let rr = radius + d;
        let sample = pos2(centre.x + rr, centre.y);
        let a = if sigma < 0.05 {
            (0.5 - sd_rrect(sample, rect, corners) / feather).clamp(0.0, 1.0)
        } else {
            blurred(sample, rect, corners, sigma)
        };
        let col = colour.gamma_multiply(a);
        for &dir in &dirs {
            mesh.colored_vertex(centre + dir * rr, col);
        }
    }
    let nu = n as u32;
    for r in 0..(dists.len() as u32 - 1) {
        let r0 = base + r * nu;
        let r1 = r0 + nu;
        for i in 0..nu {
            let j = (i + 1) % nu;
            mesh.add_triangle(r0 + i, r1 + i, r1 + j);
            mesh.add_triangle(r0 + i, r1 + j, r0 + j);
        }
    }
}

/// Gaussian CDF of `x` (for callers modelling blurred edges).
pub fn gauss_cdf(x: f32) -> f32 {
    phi(x)
}

// ------------------------------------------------------------------------------------------
// Glass
// ------------------------------------------------------------------------------------------

/// The `backdrop-filter: blur()` approximation: the nebula texture (already all soft gradients,
/// so a blur of it is itself) drawn again under the glass, which hides the stars, the orbit arc
/// and anything sharp behind the panel. `tint` is what else lies between (e.g. the scrim under
/// the drawer). Skipped in Fast (the web drops `backdrop-filter` there). `saturate()` is not
/// modelled.
#[derive(Debug, Clone, Copy)]
pub struct Frost {
    pub texture: TextureId,
    /// The screen rect the nebula texture covers.
    pub screen: Rect,
    pub tint: Option<Color32>,
}

/// One glass surface: fill, border, inset highlight, outer shadows, optional backdrop blur.
#[derive(Debug, Clone, Copy)]
pub struct Glass<'a> {
    pub fill: Fill<'a>,
    /// Border width and colour (`border: 1px solid ...`).
    pub border: Option<(f32, Color32)>,
    /// `inset 0 1px 0 colour` inside the border.
    pub highlight: Option<Color32>,
    pub shadows: &'a [BoxShadow],
    pub frost: Option<Frost>,
}

impl<'a> Glass<'a> {
    pub fn new(fill: Fill<'a>) -> Self {
        Self { fill, border: None, highlight: None, shadows: &[], frost: None }
    }
}

/// Paints a glass surface in CSS order: shadows, (blurred) backdrop, fill, border, highlight.
/// Paint decor layers ([`menu_blobs`], [`ribbons`], ...) after it inside [`padding_box`].
pub fn glass(painter: &Painter, rect: Rect, corners: impl Into<Corners>, g: &Glass<'_>, fx: Fx) {
    let corners = corners.into();
    box_shadows(painter, rect, corners, g.shadows);
    if let Some(frost) = g.frost.filter(|_| fx.full()) {
        let poly = rrect_path(rect, corners);
        let mut mesh = Mesh::with_texture(frost.texture);
        let base = 0u32;
        for &p in &poly {
            let uv = (p - frost.screen.min) / frost.screen.size();
            mesh.vertices.push(egui::epaint::Vertex { pos: p, uv: pos2(uv.x, uv.y), color: Color32::WHITE });
        }
        for i in 1..poly.len() as u32 - 1 {
            mesh.add_triangle(base, base + i, base + i + 1);
        }
        painter.add(Shape::mesh(mesh));
        if let Some(t) = frost.tint {
            fill_rrect(painter, rect, corners, Fill::Solid(t));
        }
    }
    fill_rrect(painter, rect, corners, g.fill);
    let bw = g.border.map_or(0.0, |b| b.0);
    if let Some((w, c)) = g.border.filter(|b| b.1.a() > 0 && b.0 > 0.0) {
        painter.rect_stroke(rect, corners_to_egui(corners), Stroke::new(w, c), egui::StrokeKind::Inside);
    }
    if let Some(h) = g.highlight {
        let (pr, pc) = padding_box(rect, corners, bw);
        inset_highlight(painter, pr, pc, 1.0, h);
    }
}

/// The padding box (inside a border of `border` width): where decor layers are clipped.
pub fn padding_box(rect: Rect, corners: impl Into<Corners>, border: f32) -> (Rect, Corners) {
    (rect.shrink(border), corners.into().grow(-border))
}

// ------------------------------------------------------------------------------------------
// Blobs
// ------------------------------------------------------------------------------------------

/// The three `--menu-blobs` colours: agent-1 at `--blob-a`, agent-3 at `--blob-b`, agent-2 at
/// `--blob-c` (layer order top -> bottom).
pub fn blob_colours(agent: [Color32; 3], s: [f32; 3]) -> [Color32; 3] {
    [alpha(agent[0], s[0]), alpha(agent[2], s[1]), alpha(agent[1], s[2])]
}

/// `--menu-blobs` gradients: (size, at, transparent stop), top layer first.
const MENU_BLOBS: [(Vec2, Vec2, f32); 3] = [
    (vec2(0.56, 0.48), vec2(0.18, 0.18), 0.68),
    (vec2(0.52, 0.58), vec2(0.84, 0.82), 0.70),
    (vec2(0.46, 0.42), vec2(0.54, 0.46), 0.68),
];
/// `background-size: 170% 170%, 175% 175%, 160% 160%`.
const BLOB_SIZE: [f32; 3] = [1.70, 1.75, 1.60];
/// `menu-blob-drift` positions (0%, 50%, 100%) per layer.
const DRIFT: [[[f32; 2]; 3]; 3] = [
    [[0.06, 0.12], [0.94, 0.88], [0.48, 0.52]],
    [[0.86, 0.24], [0.14, 0.76], [0.34, 0.64]],
    [[0.58, 0.86], [0.32, 0.14], [0.72, 0.30]],
];

/// How a CSS blob background moves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BlobMotion {
    /// `menu-blob-drift <period>s ease-in-out infinite alternate`, three blobs.
    Drift(f32),
    /// `menu-blob-drift-4 <period>s ...`: the toast and permission card (agent-1, agent-3 only).
    Drift4(f32),
    /// Still at `30% 20%, 70% 80%, 45% 55%`.
    Still,
    /// `.modal-sheet`: still, `background-size: 170% 900px, 175% 1040px, 160% 820px`, repeat-y.
    SheetTiles,
}

/// A CSS `background-image: var(--menu-blobs)` layer (see [`BlobMotion`]) in the padding box
/// `rect`. `colours` from [`blob_colours`].
pub fn menu_blobs(painter: &Painter, rect: Rect, corners: impl Into<Corners>, colours: [Color32; 3], motion: BlobMotion, fx: Fx) {
    let clip = rrect_path(rect, corners);
    let (w, h) = (rect.width(), rect.height());
    let layers = if matches!(motion, BlobMotion::Drift4(_)) { 2 } else { 3 };
    let pos: [[f32; 2]; 3] = match motion {
        BlobMotion::Drift(period) | BlobMotion::Drift4(period) => {
            let p = cycle(fx.deco(), period, 0.0, true);
            std::array::from_fn(|i| {
                let v = keyframes(p, &[(0.0, DRIFT[0][i]), (0.5, DRIFT[1][i]), (1.0, DRIFT[2][i])], Ease::IN_OUT);
                [v[0], v[1]]
            })
        }
        BlobMotion::Still => [[0.30, 0.20], [0.70, 0.80], [0.45, 0.55]],
        BlobMotion::SheetTiles => [[0.0, 0.0]; 3],
    };
    let mut cones = Vec::new();
    // bottom layer first
    for i in (0..layers).rev() {
        let (size, at, stop) = MENU_BLOBS[i];
        if motion == BlobMotion::SheetTiles {
            let tile_h = [900.0, 1040.0, 820.0][i];
            let iw = w * BLOB_SIZE[i];
            let mut y = rect.top();
            while y < rect.bottom() {
                let image = Rect::from_min_size(pos2(rect.left(), y), vec2(iw, tile_h));
                let cone = Cone::css(image, size, at, colours[i], stop);
                fill_cones(painter, &clip_to_rect(&clip, image), &[cone]);
                y += tile_h;
            }
            continue;
        }
        let (iw, ih) = (w * BLOB_SIZE[i], h * BLOB_SIZE[i]);
        let min = rect.min + vec2((w - iw) * pos[i][0], (h - ih) * pos[i][1]);
        let image = Rect::from_min_size(min, vec2(iw, ih));
        cones.push((clip_to_rect(&clip, image), Cone::css(image, size, at, colours[i], stop)));
    }
    for (poly, cone) in &cones {
        fill_cones(painter, poly, std::slice::from_ref(cone));
    }
    if matches!(motion, BlobMotion::Drift(_) | BlobMotion::Drift4(_)) {
        fx.animate(painter.ctx());
    }
}

/// `FxDecor kind="blobs"`: the orbit-core blob tile (agent-2, agent-3, agent-1 glows) on a 170%
/// canvas at -35%, moved by `fx-drift 13s ease-in-out infinite alternate` (Full; parked in
/// Fast). Same pixels as `orbit_core::decor::render_blobs`, as three GPU cones.
pub fn decor_blobs(painter: &Painter, rect: Rect, corners: impl Into<Corners>, colours: [Color32; 3], fx: Fx) {
    let clip = rrect_path(rect, corners);
    let p = cycle(fx.deco(), 13.0, 0.0, true);
    let [dx, dy, s] = keyframes(p, &[(0.0, [0.08, 0.06, 1.0]), (0.5, [-0.06, 0.02, 1.06]), (1.0, [0.02, -0.08, 1.0])], Ease::IN_OUT);
    let size = rect.size() * 1.7;
    let canvas = Rect::from_center_size(rect.center() + vec2(dx * size.x, dy * size.y), size * s);
    // render_blobs order (bottom first): agent-2 (blob-c), agent-3 (blob-b), agent-1 (blob-a)
    let cones = [
        Cone::css(canvas, vec2(0.46, 0.42), vec2(0.54, 0.46), colours[2], 0.68),
        Cone::css(canvas, vec2(0.52, 0.58), vec2(0.84, 0.82), colours[1], 0.70),
        Cone::css(canvas, vec2(0.56, 0.48), vec2(0.18, 0.18), colours[0], 0.68),
    ];
    fill_cones(painter, &clip, &cones);
    fx.animate(painter.ctx());
}

// ------------------------------------------------------------------------------------------
// Ribbons, edges, sheen, prism
// ------------------------------------------------------------------------------------------

/// `FxDecor kind="ribbons"`: three soft 115deg bands (agent-1 @ 20%, agent-3 @ 54%, agent-2 @
/// 84% of a 220%-wide strip, +-14%) at `--ribbon-a/b/c`, swaying (`fx-sway 7s ease-in-out
/// infinite alternate`, translate 0 -> -54.545%) while `busy` in Full. Clipped to the padding box.
pub fn ribbons(painter: &Painter, rect: Rect, corners: impl Into<Corners>, agent: [Color32; 3], strength: [f32; 3], busy: bool, fx: Fx) {
    if fx.effects == Effects::None || strength.iter().all(|s| *s <= 0.0) {
        return;
    }
    let moving = busy && fx.full();
    let p = if moving { Ease::IN_OUT.y(cycle(fx.time, 7.0, 0.0, true)) } else { 0.0 };
    let w = rect.width() * 2.2;
    let canvas = Rect::from_min_size(pos2(rect.left() - p * w * 0.545_45, rect.top()), vec2(w, rect.height()));
    let band = |c: f32, col: Color32, s: f32| [(c - 0.14, Color32::TRANSPARENT), (c, alpha(col, s)), (c + 0.14, Color32::TRANSPARENT)];
    let [a, b, c] = [band(0.20, agent[0], strength[0]), band(0.54, agent[2], strength[1]), band(0.84, agent[1], strength[2])];
    let stops = [a[0], a[1], a[2], b[0], b[1], b[2], c[0], c[1], c[2]];
    let lin = Linear { area: canvas, angle: 115.0, stops: &stops };
    let mut mesh = Mesh::default();
    lin.fill(&mut mesh, &rrect_path(rect, corners));
    painter.add(Shape::mesh(mesh));
    if moving {
        request_anim_repaint(painter.ctx(), true);
    }
}

/// The edge tile's colours (agent-1 -> 2 -> 3 -> 2 -> 1, one period per box length) as gradient
/// stops over the box, shifted by `phase` periods.
fn edge_stops(agent: [Color32; 3], phase: f32, opacity: f32) -> Vec<(f32, Color32)> {
    let ramp = [agent[0], agent[1], agent[2], agent[1]];
    let ph = phase.rem_euclid(1.0);
    (-1i32..=8)
        .map(|k| {
            let pos = k as f32 / 4.0 - ph;
            (pos, ramp[k.rem_euclid(4) as usize].gamma_multiply(opacity))
        })
        .filter(|(p, _)| *p >= -0.26 && *p <= 1.26)
        .collect()
}

/// Flow phase of `fx-slide` / `fx-slide-v` (2.4 s linear) while busy in Full.
fn slide(busy: bool, fx: Fx, ctx: &Context) -> f32 {
    if busy && fx.full() {
        request_anim_repaint(ctx, true);
        cycle(fx.time, 2.4, 0.0, false)
    } else {
        0.0
    }
}

/// `FxDecor kind="edge"` as a horizontal hairline (`.fx-edge-bottom`: the top bar's bottom 2 px,
/// `opacity` .9). Flows left (`fx-slide`, one box width per 2.4 s) while `busy` in Full.
pub fn edge_h(painter: &Painter, strip_rect: Rect, agent: [Color32; 3], opacity: f32, busy: bool, fx: Fx) {
    if fx.effects == Effects::None {
        return;
    }
    let ph = slide(busy, fx, painter.ctx());
    let stops = edge_stops(agent, ph, opacity);
    let mut mesh = Mesh::default();
    Linear { area: strip_rect, angle: 90.0, stops: &stops }.fill(&mut mesh, &rrect_path(strip_rect, 0.0));
    painter.add(Shape::mesh(mesh));
}

/// `FxDecor kind="edge-v"` (`.fx-edge-right`: the drawer's right 2 px, `opacity` .8). Flows down
/// (`fx-slide-v`) while `busy` in Full. At rest it shows the tile's second half (translate -50%),
/// which is the same period.
pub fn edge_v(painter: &Painter, strip_rect: Rect, agent: [Color32; 3], opacity: f32, busy: bool, fx: Fx) {
    if fx.effects == Effects::None {
        return;
    }
    let ph = slide(busy, fx, painter.ctx());
    let stops = edge_stops(agent, -ph, opacity);
    let mut mesh = Mesh::default();
    Linear { area: strip_rect, angle: 180.0, stops: &stops }.fill(&mut mesh, &rrect_path(strip_rect, 0.0));
    painter.add(Shape::mesh(mesh));
}

/// `FxDecor kind="edge" .fx-ring`: the edge tile seen through a `width` ring mask around `rect`
/// (the composer: `rect` = its box expanded by 1 px, radius 20, width 1.5, `opacity` .75, 1 when
/// focused). Colour follows x like the tile; flows while `busy` in Full.
#[allow(clippy::too_many_arguments)]
pub fn edge_ring(painter: &Painter, rect: Rect, corners: impl Into<Corners>, width: f32, agent: [Color32; 3], opacity: f32, busy: bool, fx: Fx) {
    let corners = corners.into();
    if fx.effects == Effects::None {
        painter.rect_stroke(rect, corners_to_egui(corners), Stroke::new(width, agent[0].gamma_multiply(opacity)), egui::StrokeKind::Inside);
        return;
    }
    let ph = slide(busy, fx, painter.ctx());
    let stops = edge_stops(agent, ph, opacity);
    let lin = Linear { area: rect, angle: 90.0, stops: &stops };
    let (d, k) = lin.line();
    if !(busy && fx.full()) {
        let mut h = DefaultHasher::new();
        (
            0u8,
            rect.min.x.to_bits(),
            rect.min.y.to_bits(),
            rect.max.x.to_bits(),
            rect.max.y.to_bits(),
            corners.nw.to_bits(),
            corners.ne.to_bits(),
            corners.se.to_bits(),
            corners.sw.to_bits(),
            width.to_bits(),
            agent,
            opacity.to_bits(),
        )
            .hash(&mut h);
        feather(painter).to_bits().hash(&mut h);
        cached_ring(painter, rect, corners, width, 48.0, h.finish(), |p| lin.at(d.dot(p.to_vec2()) - k));
    } else {
        ring_with_step(painter, rect, corners, width, 48.0, |p| lin.at(d.dot(p.to_vec2()) - k));
    }
}

/// `edge-breathe 1.4s ease-in-out infinite`: (opacity, saturate, brightness) to apply to the
/// launching edge glow. See the table: only the top bar glow, and only while not busy.
pub fn edge_breathe(fx: Fx) -> (f32, f32, f32) {
    let p = cycle(fx.time, 1.4, 0.0, false);
    let [o, s, b] = keyframes(p, &[(0.0, [0.35, 0.8, 1.0]), (0.5, [1.0, 1.4, 1.15]), (1.0, [0.35, 0.8, 1.0])], Ease::IN_OUT);
    (o, s, b)
}

/// CSS `filter: saturate(s) brightness(b)` on one colour.
pub fn filter_colour(c: Color32, saturate: f32, brightness: f32) -> Color32 {
    let [r, g, b, a] = c.to_srgba_unmultiplied().map(|v| v as f32 / 255.0);
    // CSS saturate matrix (Rec.709 luma), applied to sRGB values like the browser
    let s = saturate;
    let m = |l: f32, x: f32| l + (x - l) * s;
    let lr = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let (r2, g2, b2) = (m(lr, r), m(lr, g), m(lr, b));
    let q = |v: f32| ((v * brightness).clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(q(r2), q(g2), q(b2), (a * 255.0).round() as u8)
}

/// The `--sheen` layer (static): two radial glows (`60% 120% at 12% 0%` agent-1, `55% 120% at
/// 88% 100%` agent-3, to transparent 70%, on a 160% x 100% image).
/// `extra` adds the drawer's corner glow (`.drawer::before`). Nothing in Black Hole except its
/// own drawer glow.
pub fn sheen(painter: &Painter, rect: Rect, corners: impl Into<Corners>, agent: [Color32; 3], theme: &FxTheme, drawer: bool) {
    let clip = rrect_path(rect, corners);
    let mut cones = Vec::new();
    if drawer {
        cones.push(if theme.black_hole {
            Cone::css(rect, vec2(0.85, 0.28), vec2(0.0, 0.0), alpha(agent[1], 0.14), 0.72)
        } else {
            Cone::css(rect, vec2(0.90, 0.40), vec2(0.0, 0.0), alpha(agent[0], 0.24), 0.80)
        });
    }
    if let Some([a, b]) = theme.sheen {
        let image = Rect::from_min_size(rect.min, vec2(rect.width() * 1.6, rect.height()));
        cones.push(Cone::css(image, vec2(0.55, 1.2), vec2(0.88, 1.0), alpha(agent[2], b), 0.70));
        cones.push(Cone::css(image, vec2(0.60, 1.2), vec2(0.12, 0.0), alpha(agent[0], a), 0.70));
    }
    // the drawer glow is the bottom layer of `.drawer::before`; sheen layers sit above it
    fill_cones(painter, &clip, &cones);
}

/// `prism-scan`: the 2 px line `linear-gradient(90deg, transparent, agent-1 25%, white .85 50%,
/// agent-3 75%, transparent)` on a 220% image sliding 0% -> 100% (4.5 s ease-in-out alternate;
/// parked in Fast). `line` is the 2 px rect, `clip` the menu's shape (convex) it sits in.
pub fn prism_line(painter: &Painter, line: Rect, clip: &[Pos2], agent: [Color32; 3], fx: Fx) {
    if fx.effects == Effects::None {
        return;
    }
    let p = Ease::IN_OUT.y(cycle(fx.deco(), 4.5, 0.0, true));
    let w = line.width() * 2.2;
    let image = Rect::from_min_size(pos2(line.left() - (w - line.width()) * p, line.top()), vec2(w, line.height()));
    let stops = [
        (0.0, Color32::TRANSPARENT),
        (0.25, agent[0]),
        (0.5, Color32::from_white_alpha((0.85f32 * 255.0).round() as u8)),
        (0.75, agent[2]),
        (1.0, Color32::TRANSPARENT),
    ];
    let poly = clip_to_rect(clip, line);
    let mut mesh = Mesh::default();
    Linear { area: image, angle: 90.0, stops: &stops }.fill(&mut mesh, &poly);
    painter.add(Shape::mesh(mesh));
    fx.animate(painter.ctx());
}

/// `.meta-pill::after`: a 115deg white glint (transparent 20%, .22 at 48%, transparent 76%)
/// sweeping from -120% to 120% of the pill (`transition: transform 520ms (.22,1,.36,1)`) while
/// `pressed`, and back when released. Keyed by `id`.
pub fn pill_glint(painter: &Painter, id: Id, rect: Rect, corners: impl Into<Corners>, pressed: bool) {
    let p = tween(painter.ctx(), id, if pressed { 1.0 } else { 0.0 }, 0.52, Ease::GLINT);
    pill_glint_at(painter, rect, corners, p);
}

/// The glint at sweep progress `p` (0 = parked at -120%, 1 = at +120%).
pub fn pill_glint_at(painter: &Painter, rect: Rect, corners: impl Into<Corners>, p: f32) {
    if flat(painter.ctx()) {
        return;
    }
    if p <= 0.0 || p >= 1.0 {
        return;
    }
    let dx = (-1.2 + 2.4 * p) * rect.width();
    let stops = [(0.20, Color32::TRANSPARENT), (0.48, Color32::from_white_alpha(56)), (0.76, Color32::TRANSPARENT)];
    let mut mesh = Mesh::default();
    Linear { area: rect.translate(vec2(dx, 0.0)), angle: 115.0, stops: &stops }.fill(&mut mesh, &rrect_path(rect, corners));
    painter.add(Shape::mesh(mesh));
}

/// `ring-flow`: the Orbit composer rim shine — two opposite bright glints (white and
/// agent-tinted white) orbiting smoothly 360° around the full composer perimeter while `busy`
/// in Full mode (`2.4 s`, zero snapping), and parked cleanly when idle or in Fast mode.
pub fn ring_glint(painter: &Painter, rect: Rect, corners: impl Into<Corners>, width: f32, agent1: Color32, busy: bool, fx: Fx) {
    let corners = corners.into();
    let p = if busy && fx.full() { cycle(fx.deco(), 2.4, 0.0, false) } else { 0.0 };
    let theta = p * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
    let c = rect.center();
    let rx = rect.width() * 0.5;
    let ry = rect.height() * 0.5;
    let white = Color32::from_white_alpha(242);
    let tip = color_mix(agent1, 0.9, Color32::WHITE);
    let cones = [
        Cone {
            centre: pos2(c.x + theta.cos() * rx, c.y + theta.sin() * ry),
            radii: vec2(0.22 * rect.width(), 0.72 * rect.height()) * 0.7,
            colour: white,
        },
        Cone {
            centre: pos2(c.x - theta.cos() * rx, c.y - theta.sin() * ry),
            radii: vec2(0.18 * rect.width(), 0.65 * rect.height()) * 0.7,
            colour: tip,
        },
    ];
    let eval = |q: Pos2| {
        let mut col = Color32::TRANSPARENT;
        for cone in &cones {
            let r = ((q - cone.centre) / cone.radii).length();
            let a = (1.0 - r).max(0.0);
            if a > 0.0 {
                col = mix(col, cone.colour, a);
            }
        }
        col
    };
    if !(busy && fx.full()) {
        let mut h = DefaultHasher::new();
        (
            1u8,
            rect.min.x.to_bits(),
            rect.min.y.to_bits(),
            rect.max.x.to_bits(),
            rect.max.y.to_bits(),
            corners.nw.to_bits(),
            corners.ne.to_bits(),
            corners.se.to_bits(),
            corners.sw.to_bits(),
            width.to_bits(),
            agent1,
            feather(painter).to_bits(),
        )
            .hash(&mut h);
        cached_ring(painter, rect, corners, width, 48.0, h.finish(), eval);
    } else {
        // the glints only show through the ring mask
        ring_with_step(painter, rect, corners, width, 48.0, eval);
        fx.animate(painter.ctx());
    }
}

// ------------------------------------------------------------------------------------------
// Status loops
// ------------------------------------------------------------------------------------------

/// `.spinner`: 24 px circle, 2 px `--border-strong` track, top quarter `--agent-2`, `spin 0.8s
/// linear infinite`. Keeps spinning in Fast (web).
pub fn spinner(painter: &Painter, centre: Pos2, size: f32, track: Color32, head: Color32, fx: Fx) {
    let r = size / 2.0 - 1.0;
    painter.circle_stroke(centre, r, Stroke::new(2.0, track));
    let rot = cycle(fx.time, 0.8, 0.0, false) * std::f32::consts::TAU;
    let start = 225f32.to_radians() + rot;
    let pts: Vec<Pos2> = (0..=16).map(|k| {
        let a = start + std::f32::consts::FRAC_PI_2 * k as f32 / 16.0;
        centre + vec2(a.cos(), a.sin()) * r
    }).collect();
    painter.add(Shape::line(pts, Stroke::new(2.0, head)));
    request_anim_repaint(painter.ctx(), false);
}

/// `pulse 1.2s ease-in-out infinite` opacity (0.35 <-> 1).
pub fn pulse_opacity(fx: Fx) -> f32 {
    let p = cycle(fx.time, 1.2, 0.0, false);
    keyframes(p, &[(0.0, [0.35]), (0.5, [1.0]), (1.0, [0.35])], Ease::IN_OUT)[0]
}

/// `.dot-pulse`: an 8 px dot in `colour` (currentColor) pulsing. Runs in Fast too (web).
pub fn dot_pulse(painter: &Painter, centre: Pos2, colour: Color32, fx: Fx) {
    painter.circle_filled(centre, 4.0, colour.gamma_multiply(pulse_opacity(fx)));
    request_anim_repaint(painter.ctx(), false);
}

/// `.typing-dots`: three 7 px dots, 4 px apart (agent-2, agent-3, agent-1), `bounce 1.1s
/// ease-in-out infinite` with 0 / .15 / .3 s delays. `left` = left edge, vertical centre.
/// Returns the width (25 px).
pub fn typing_dots(painter: &Painter, left: Pos2, agent: [Color32; 3], fx: Fx) -> f32 {
    let colours = [agent[1], agent[2], agent[0]];
    for (i, c) in colours.iter().enumerate() {
        let p = cycle(fx.time, 1.1, 0.15 * i as f32, false);
        let [y, o] = keyframes(p, &[(0.0, [0.0, 0.6]), (0.4, [-4.0, 1.0]), (0.8, [0.0, 0.6]), (1.0, [0.0, 0.6])], Ease::IN_OUT);
        painter.circle_filled(left + vec2(3.5 + 11.0 * i as f32, y), 3.5, c.gamma_multiply(o));
    }
    request_anim_repaint(painter.ctx(), false);
    25.0
}

/// `.launch-ring`: a 14 px ring (2 px agent-1) and its `::after` (18 px, 2 px agent-2) growing to
/// 2.2x while fading out (`launch-pulse 1.4s ease-out infinite`).
pub fn launch_ring(painter: &Painter, centre: Pos2, agent: [Color32; 3], fx: Fx) {
    painter.circle_stroke(centre, 6.0, Stroke::new(2.0, agent[0]));
    let p = Ease::OUT.y(cycle(fx.time, 1.4, 0.0, false));
    let (s, o) = (1.0 + 1.2 * p, 0.9 * (1.0 - p));
    painter.circle_stroke(centre, 8.0 * s, Stroke::new(2.0 * s, agent[1].gamma_multiply(o)));
    request_anim_repaint(painter.ctx(), false);
}

/// `fx-pulse 1.8s ease-in-out infinite` opacity (0 <-> 1), Full only (0 in Fast: the rule only
/// exists under `[data-effects='full']`).
pub fn fx_pulse(fx: Fx) -> f32 {
    if !fx.full() {
        return 0.0;
    }
    let p = cycle(fx.time, 1.8, 0.0, false);
    keyframes(p, &[(0.0, [0.0]), (0.5, [1.0]), (1.0, [0.0])], Ease::IN_OUT)[0]
}

/// `.step-in_progress .step-badge::after`: `0 0 0 6px --agent-soft, 0 0 12px --agent-2` at
/// [`fx_pulse`] opacity around the badge.
pub fn step_glow(painter: &Painter, badge: Rect, corners: impl Into<Corners>, soft: Color32, agent2: Color32, fx: Fx) {
    let o = fx_pulse(fx);
    if o <= 0.0 {
        return;
    }
    box_shadows(painter, badge, corners, &[BoxShadow::new(0.0, 0.0, 0.0, 6.0, soft.gamma_multiply(o)), BoxShadow::new(0.0, 0.0, 12.0, 0.0, agent2.gamma_multiply(o))]);
    fx.animate(painter.ctx());
}

/// `.permission-icon` `glow-warn 2s ease-in-out infinite`: `0 0 14px warning 45%` fading in and
/// out (the shadow's blur animates too). Parked on frame 0 (no glow) in Fast.
pub fn glow_warn(painter: &Painter, rect: Rect, corners: impl Into<Corners>, warning: Color32, fx: Fx) {
    let p = cycle(fx.deco(), 2.0, 0.0, false);
    let k = keyframes(p, &[(0.0, [0.0]), (0.5, [1.0]), (1.0, [0.0])], Ease::IN_OUT)[0];
    if k > 0.001 {
        box_shadows(painter, rect, corners, &[BoxShadow::new(0.0, 0.0, 14.0 * k, 0.0, alpha(warning, 0.45 * k))]);
    }
    fx.animate(painter.ctx());
}

// ------------------------------------------------------------------------------------------
// Presence (popup enter/exit) and transitions
// ------------------------------------------------------------------------------------------

/// Which entry/exit a popup uses (see the table).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    /// `float-in 260ms cubic-bezier(.22,1.12,.36,1)` + `[data-presence='exit']`.
    Float,
    /// The toast's `float-in` (`cubic-bezier(.22,1.18,.36,1)`).
    FloatToast,
    /// `.modal-sheet`: floats in; on exit its backdrop fades and the sheet sinks 36 px.
    Sheet,
    /// `scrim-in 220ms ease-out`; exit fades only.
    Scrim,
}

/// A popup's state this frame. Keep drawing it (with the last content) while `mounted`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Presence {
    pub mounted: bool,
    pub opacity: f32,
    /// CSS `translate` (y down).
    pub offset: Vec2,
    /// CSS `scale` about the box centre.
    pub scale: f32,
    pub animating: bool,
    pub exiting: bool,
}

impl Presence {
    pub const SHOWN: Presence = Presence { mounted: true, opacity: 1.0, offset: Vec2::ZERO, scale: 1.0, animating: false, exiting: false };
    /// The layer transform for a popup whose box is `rect` (`ctx.set_transform_layer`).
    pub fn transform(&self, rect: Rect) -> TSTransform {
        let c = rect.center().to_vec2();
        TSTransform::new(c * (1.0 - self.scale) + self.offset, self.scale)
    }
    /// `rect` scaled about its centre and translated.
    pub fn apply(&self, rect: Rect) -> Rect {
        self.transform(rect) * rect
    }
}

#[derive(Debug, Clone, Copy)]
struct PresenceMem {
    open: bool,
    since: f64,
    /// (opacity, translate y, scale) when the exit started.
    from: [f32; 3],
    entering: bool,
}

/// `usePresence` + the CSS enter/exit motion, keyed by `id`. While closing it stays `mounted`
/// for 220 ms (`PRESENCE_EXIT_MS`). Reopening during the exit snaps back (the entry animation
/// doesn't replay, like the web). Plays in Fast too.
pub fn presence(ctx: &Context, id: Id, open: bool, motion: Motion) -> Presence {
    if flat(ctx) {
        ctx.data_mut(|data| data.remove::<PresenceMem>(id));
        return Presence { mounted: open, ..Presence::SHOWN };
    }
    let now = ctx.input(|i| i.time);
    let mem = ctx.data(|d| d.get_temp::<PresenceMem>(id));
    let mut m = match mem {
        Some(m) => m,
        None if open => PresenceMem { open: true, since: now, from: [1.0, 0.0, 1.0], entering: true },
        None => return Presence { mounted: false, ..Presence::SHOWN },
    };
    let entry = |m: &PresenceMem| -> Presence { if m.entering { entry_at(motion, (now - m.since) as f32) } else { Presence::SHOWN } };
    if open != m.open {
        if open {
            // back during the exit: snap to shown (no entry replay)
            m = PresenceMem { open: true, since: now, from: [1.0, 0.0, 1.0], entering: false };
        } else {
            let cur = entry(&m);
            m = PresenceMem { open: false, since: now, from: [cur.opacity, cur.offset.y, cur.scale], entering: false };
        }
    }
    let out = if m.open {
        let p = entry(&m);
        if !p.animating {
            m.entering = false;
        }
        p
    } else {
        let [opacity, y, scale] = m.from;
        let from = Presence { opacity, offset: vec2(0.0, y), scale, ..Presence::SHOWN };
        let p = exit_at(motion, (now - m.since) as f32, from);
        if !p.mounted {
            ctx.data_mut(|d| d.remove::<PresenceMem>(id));
            return p;
        }
        p
    };
    ctx.data_mut(|d| d.insert_temp(id, m));
    if out.animating {
        ctx.request_repaint();
    }
    out
}

/// The entry motion of a popup egui opens and closes itself (tooltip, context menu). One that
/// wasn't drawn in the last pass opens anew; there is no exit motion.
pub fn entry(ctx: &Context, id: Id, motion: Motion) -> Presence {
    if flat(ctx) {
        return Presence::SHOWN;
    }
    let now = ctx.input(|i| i.time);
    let pass = ctx.cumulative_pass_nr();
    let since = ctx.data_mut(|d| {
        let (since, last) = d.get_temp_mut_or(id.with("acrux-entry"), (now, pass));
        if pass > *last + 1 {
            *since = now;
        }
        *last = pass;
        *since
    });
    let p = entry_at(motion, (now - since) as f32);
    if p.animating {
        ctx.request_repaint();
    }
    p
}

/// The entry motion `elapsed` seconds after mounting.
pub fn entry_at(motion: Motion, elapsed: f32) -> Presence {
    if motion == Motion::Scrim {
        // scrim-in 220ms ease-out (opacity only)
        let x = (elapsed / 0.22).clamp(0.0, 1.0);
        return Presence { opacity: Ease::OUT.y(x), animating: x < 1.0, ..Presence::SHOWN };
    }
    // float-in 260ms: from { opacity: 0; translate: 0 16px; scale: .97 }
    let x = (elapsed / 0.26).clamp(0.0, 1.0);
    let k = if motion == Motion::FloatToast { Ease::FLOAT_TOAST } else { Ease::FLOAT }.y(x);
    Presence { opacity: k.clamp(0.0, 1.0), offset: vec2(0.0, 16.0 * (1.0 - k)), scale: 0.97 + 0.03 * k, animating: x < 1.0, ..Presence::SHOWN }
}

/// The exit motion `elapsed` seconds after closing, starting from `from`: `[data-presence=exit]`
/// (opacity 200ms ease-in, translate 18px 220ms (.5,0,.75,0), scale .985 220ms ease-in; the
/// sheet sinks 36px, scrims only fade). Unmounted after 220 ms.
pub fn exit_at(motion: Motion, elapsed: f32, from: Presence) -> Presence {
    if elapsed >= 0.22 {
        return Presence { mounted: false, ..Presence::SHOWN };
    }
    let (o0, y0, s0) = (from.opacity, from.offset.y, from.scale);
    let ko = Ease::IN.y((elapsed / 0.2).min(1.0));
    let kt = Ease::SINK.y(elapsed / 0.22);
    let ks = Ease::IN.y(elapsed / 0.22);
    let (ty_end, s_end) = match motion {
        Motion::Scrim => (y0, s0),
        Motion::Sheet => (36.0, s0),
        _ => (18.0, 0.985),
    };
    Presence {
        mounted: true,
        opacity: o0 * (1.0 - ko),
        offset: vec2(0.0, y0 + (ty_end - y0) * kt),
        scale: s0 + (s_end - s0) * ks,
        animating: true,
        exiting: true,
    }
}

#[derive(Debug, Clone, Copy)]
struct TweenMem {
    from: f32,
    to: f32,
    since: f64,
}

/// A CSS `transition: <prop> <dur> <ease>` of one number keyed by `id`: changing `target` starts
/// from the current value (retargetable, no cooldown). Starts at `target` the first time.
pub fn tween(ctx: &Context, id: Id, target: f32, dur: f32, ease: Ease) -> f32 {
    let now = ctx.input(|i| i.time);
    let value = |m: &TweenMem| {
        let x = if dur <= 0.0 { 1.0 } else { ((now - m.since) as f32 / dur).clamp(0.0, 1.0) };
        (m.from + (m.to - m.from) * ease.y(x), x >= 1.0)
    };
    let stored = ctx.data(|d| d.get_temp::<TweenMem>(id));
    let mut m = stored.unwrap_or(TweenMem { from: target, to: target, since: now });
    if m.to != target {
        let (cur, _) = value(&m);
        m = TweenMem { from: cur, to: target, since: now };
    }
    if stored.is_none() || m.since == now {
        ctx.data_mut(|d| d.insert_temp(id, m));
    }
    let (v, done) = value(&m);
    if !done {
        ctx.request_repaint();
    }
    v
}

// ------------------------------------------------------------------------------------------
// Recipes: whole web surfaces (exact layer order of the CSS)
// ------------------------------------------------------------------------------------------

/// What every surface recipe needs besides its rect.
#[derive(Debug, Clone, Copy)]
pub struct Env<'a> {
    pub t: &'a Tokens,
    /// The backdrop-blur source (`Backdrop::frost`); ignored in Fast.
    pub frost: Option<Frost>,
    /// `<html data-busy>`: the agent is streaming.
    pub busy: bool,
    /// `<html data-phase='launching'>`: a local model is loading.
    pub launching: bool,
    pub fx: Fx,
}

/// `.topbar`: `--glass` + blur(16) saturate(140), `::before` sheen, ribbons, the 2 px flowing
/// edge (opacity .9) and its glow (`.topbar::after` 0 0 10px agent-2 45%, opacity .9; breathes
/// while `launching` and not `busy`). Paint before the bar's content.
pub fn topbar(painter: &Painter, rect: Rect, env: &Env<'_>) {
    let Env { t, frost, busy, launching, fx } = *env;
    glass(painter, rect, 0.0, &Glass { frost, ..Glass::new(Fill::Solid(t.glass)) }, fx);
    sheen(painter, rect, 0.0, t.agent, &t.fx, false);
    ribbons(painter, rect, 0.0, t.agent, t.fx.ribbon, busy, fx);
    let line = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 2.0), rect.max);
    let mut glow = 0.9;
    let (mut sat, mut bright) = (1.0, 1.0);
    if launching && !busy {
        let (o, s, b) = edge_breathe(fx);
        glow *= o;
        (sat, bright) = (s, b);
        request_anim_repaint(painter.ctx(), false);
    }
    let gc = filter_colour(alpha(t.agent[1], 0.45), sat, bright).gamma_multiply(glow);
    box_shadows(painter, line, 0.0, &[BoxShadow::new(0.0, 0.0, 10.0, 0.0, gc)]);
    edge_h(painter, line, t.agent, 0.9, busy, fx);
}

/// Dotfiles Paper slanted diagonal accent stripe (``/`` geometry) along a pill or card edge.
pub fn paper_slash_trim(painter: &Painter, rect: Rect, color: Color32, on_right: bool) {
    if rect.height() < 6.0 || rect.width() < 12.0 {
        return;
    }
    let w = (rect.height() * 0.24).clamp(4.0, 8.0);
    let slant = (rect.height() * 0.28).clamp(4.0, 10.0);
    let pts = if on_right {
        vec![
            pos2(rect.right() - w, rect.top()),
            pos2(rect.right(), rect.top()),
            pos2(rect.right() - slant.min(w), rect.bottom()),
            pos2(rect.right() - w - slant, rect.bottom()),
        ]
    } else {
        vec![
            pos2(rect.left() + slant, rect.top()),
            pos2(rect.left() + slant + w, rect.top()),
            pos2(rect.left() + w, rect.bottom()),
            pos2(rect.left(), rect.bottom()),
        ]
    };
    let clipped = clip_to_rect(&pts, rect);
    let mut mesh = Mesh::default();
    fan(&mut mesh, &clipped, |_| color);
    if !mesh.is_empty() {
        painter.add(Shape::mesh(mesh));
    }
}

/// `.composer`: radius & border from `t.shape` (Orbit: 20 px glass + flowing ring; Paper: 4 px
/// parchment + bold `#b25435` border + warm amber offset shadow). Paint before the composer's content.
pub fn composer(painter: &Painter, rect: Rect, env: &Env<'_>, focus_line: Option<Color32>) {
    let Env { t, frost, busy, fx, .. } = *env;
    let light_color = t.fx.light_color;
    let shape = t.shape;
    let r = shape.composer_radius;
    let a2 = t.agent[1];
    let focused = focus_line.is_some();
    let shadows = if let Some(tint) = shape.shadow_tint {
        let [ox, oy] = shape.shadow_offset;
        vec![BoxShadow::new(ox, oy, 16.0, 0.0, tint)]
    } else {
        let base = BoxShadow::new(0.0, -4.0, 30.0, 0.0, Color32::from_black_alpha(64));
        if light_color {
            vec![BoxShadow::new(0.0, -4.0, 30.0, 0.0, Color32::from_rgba_unmultiplied(34, 48, 120, 36))]
        } else if busy {
            vec![base, BoxShadow::new(0.0, 0.0, 26.0, 0.0, alpha(a2, 0.28))]
        } else if focused {
            vec![base, BoxShadow::new(0.0, 0.0, 22.0, 0.0, alpha(a2, 0.25))]
        } else {
            vec![base, BoxShadow::new(0.0, 0.0, 0.0, 1.0, alpha(a2, 0.10))]
        }
    };
    let bw = if focused { shape.border_width } else { shape.border_subtle };
    let border = if shape.paper_trim {
        Some((bw, if focused { t.border_strong } else { t.border }))
    } else if shape.border_width > 1.05 {
        Some((bw, focus_line.unwrap_or(t.border_strong)))
    } else {
        focus_line.map(|colour| (bw, colour))
    };
    let stops = [(0.0, t.glass_strong_grad[0]), (1.0, t.glass_strong_grad[1])];
    let use_frost = if shape.glass_strength > 0.05 { frost } else { None };
    glass(painter, rect, r, &Glass { border, shadows: &shadows, frost: use_frost, ..Glass::new(Fill::Linear(150.0, &stops)) }, fx);
    let (pr, pc) = padding_box(rect, r, bw);
    if shape.glass_strength > 0.05 {
        ribbons(painter, pr, pc, t.agent, t.fx.ribbon, busy, fx);
        sheen(painter, pr, pc, t.agent, &t.fx, false);
        edge_ring(painter, rect.expand(1.0), grow_radius(r, 1.0), 1.5, t.agent, if focused { 1.0 } else { 0.75 }, busy, fx);
        ring_glint(painter, rect.expand(1.0), grow_radius(r, 1.0), 1.5, t.agent[0], busy, fx);
    } else if shape.paper_trim && (focused || busy) {
        // Paper/dotfiles top accent strip when focused or streaming.
        let strip = Rect::from_min_max(pos2(pr.left(), pr.top()), pos2(pr.right(), pr.top() + 2.5));
        let accent = if busy { t.agent[0] } else { t.border_strong };
        painter.rect_filled(strip, 0.0, accent);
    }
}

/// `.drawer` (304 px, right border): open shadow, `--glass-strong-grad` + blur(20) saturate(150)
/// over the scrim, decor blobs, ribbons, the `::before` sheen + corner glow, the right edge.
/// `open` = `.drawer-open` (its shadow). Paint before the drawer's content. Pass Fast while it is
/// closed (nothing animates inside the closed drawer).
pub fn drawer(painter: &Painter, rect: Rect, env: &Env<'_>, open: bool) {
    let Env { t, frost, busy, fx, .. } = *env;
    let light_color = t.fx.light_color;
    let shape = t.shape;
    let shadow = [BoxShadow::new(12.0, 0.0, 40.0, 0.0, if light_color { Color32::from_rgba_unmultiplied(34, 48, 120, 51) } else { Color32::from_black_alpha(102) })];
    let stops = [(0.0, t.glass_strong_grad[0]), (1.0, t.glass_strong_grad[1])];
    let frost = if shape.glass_strength > 0.05 { frost.map(|f| Frost { tint: f.tint.or(Some(t.scrim)), ..f }) } else { None };
    let shadows: &[BoxShadow] = if open { &shadow } else { &[] };
    glass(painter, rect, 0.0, &Glass { shadows, frost, ..Glass::new(Fill::Linear(150.0, &stops)) }, fx);
    let bw = shape.border_width;
    painter.rect_filled(Rect::from_min_max(pos2(rect.right() - bw, rect.top()), rect.max), 0.0, if shape.paper_trim { t.border_strong } else { t.border });
    let pr = Rect::from_min_max(rect.min, pos2(rect.right() - bw, rect.bottom()));
    if shape.glass_strength > 0.05 {
        decor_blobs(painter, pr, 0.0, blob_colours(t.agent, t.fx.blob), fx);
        ribbons(painter, pr, 0.0, t.agent, t.fx.ribbon, busy, fx);
        sheen(painter, pr, 0.0, t.agent, &t.fx, true);
        let edge = Rect::from_min_max(pos2(pr.right() - 2.0, pr.top()), pr.max);
        edge_v(painter, edge, t.agent, 0.8, busy, fx);
    }
}

/// The floating surfaces (one look per web class).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Floating {
    /// Composer popups (model and slash command menus): radius 14, plain top edge.
    SlashMenu,
    /// `.workspace-popover`: radius 14.
    WorkspacePopover,
    /// `.modal-sheet` (Settings): radius 22 22 0 0, tiled still blobs, no blur. Paint the
    /// `.modal-sheet-top` header with [`sheet_header`].
    ModalSheet,
    /// `.dir-picker` (inside the drawer): `--glass`, drifting blobs, top border.
    DirPicker,
    /// `.toast`: pill, 1.5 px `--agent-grad` border, 2 drifting blobs.
    Toast,
    /// `.permission-card`: radius 14, 1.5 px warning gradient border, 2 drifting blobs.
    PermissionCard,
    /// `.usage-notice` in `tone` (the usage colour, see `ui::usage::usage_colour`): radius 14.
    UsageNotice { tone: Color32 },
    /// `.unavailable-callout`: radius 14, `--glass`, decor blobs (the web's warning tint is
    /// overridden by `background-image: none`).
    UnavailableCallout,
    /// `.editor-home-card`: radius 14, `--glass-strong`, `--border-strong`, decor blobs.
    EditorHomeCard,
}

/// Paints one floating surface's background layers (glass, shadows, borders, blobs, prism).
/// Draw it inside the popup's transformed layer ([`presence`]); paint content after it.
pub fn floating(painter: &Painter, rect: Rect, kind: Floating, env: &Env<'_>) {
    let Env { t, frost, fx, .. } = *env;
    let light_color = t.fx.light_color;
    let shape = t.shape;
    let card_r = shape.card_radius;
    let sheet_r = shape.sheet_radius;
    let bw = shape.border_width;
    let use_glass = shape.glass_strength > 0.05;
    let use_frost = if use_glass { frost } else { None };
    let white = |a: f32| Color32::from_white_alpha((a * 255.0).round() as u8);
    let black = |a: f32| Color32::from_black_alpha((a * 255.0).round() as u8);
    let blobs = blob_colours(t.agent, t.fx.blob);
    let paper_shadow = |blur: f32| {
        shape.shadow_tint.map(|tint| {
            let [ox, oy] = shape.shadow_offset;
            vec![BoxShadow::new(ox, oy, blur, 0.0, tint)]
        })
    };
    match kind {
        Floating::SlashMenu | Floating::WorkspacePopover => {
            let menu = kind == Floating::SlashMenu;
            let shadows = paper_shadow(18.0).unwrap_or_else(|| {
                if light_color && menu {
                    vec![BoxShadow::new(0.0, -4.0, 30.0, 0.0, Color32::from_rgba_unmultiplied(34, 48, 120, 36))]
                } else {
                    vec![BoxShadow::new(0.0, 16.0, 46.0, 0.0, black(0.45)), BoxShadow::new(0.0, 0.0, 28.0, 0.0, alpha(t.agent[0], 0.2))]
                }
            });
            let highlight = (!menu && use_glass).then_some(white(0.2));
            glass(painter, rect, card_r, &Glass { border: Some((bw, t.border_strong)), highlight, shadows: &shadows, frost: use_frost, ..Glass::new(Fill::Solid(t.glass_strong)) }, fx);
            if use_glass {
                let (pr, pc) = padding_box(rect, card_r, bw);
                menu_blobs(painter, pr, pc, blobs, BlobMotion::Drift(12.0), fx);
            }
        }
        Floating::ModalSheet => {
            let shadows = paper_shadow(20.0).unwrap_or_else(|| {
                if t.fx.light {
                    vec![BoxShadow::new(0.0, -4.0, 30.0, 0.0, Color32::from_rgba_unmultiplied(40, 50, 110, 36))]
                } else {
                    vec![BoxShadow::new(0.0, -14.0, 48.0, 0.0, black(0.45)), BoxShadow::new(0.0, 0.0, 36.0, 0.0, alpha(t.agent[1], 0.18))]
                }
            });
            let fill = if t.fx.black_hole {
                Color32::from_rgb(5, 5, 8)
            } else if shape.paper_trim {
                t.glass_strong
            } else {
                color_mix(t.glass_strong, 0.55, t.bg)
            };
            let c = if shape.paper_trim { Corners::from(sheet_r) } else { Corners::top(sheet_r) };
            let highlight = use_glass.then_some(white(if t.fx.light { 0.5 } else { 0.2 }));
            glass(painter, rect, c, &Glass { shadows: &shadows, highlight, ..Glass::new(Fill::Solid(fill)) }, fx);
            let (pr, pc) = padding_box(rect, c, bw);
            if shape.paper_trim {
                ring(painter, rect, c, bw, |_| t.border_strong);
            } else {
                // border without the bottom side
                ring(painter, rect, c, bw, |p| if p.y > pr.bottom() - 0.5 { Color32::TRANSPARENT } else { t.border_strong });
            }
            if use_glass {
                menu_blobs(painter, Rect::from_min_max(pr.min, pos2(pr.right(), rect.bottom())), pc, blobs, BlobMotion::SheetTiles, fx);
            }
        }
        Floating::DirPicker => {
            glass(painter, rect, 0.0, &Glass::new(Fill::Solid(t.glass)), fx);
            if use_glass {
                menu_blobs(painter, rect, 0.0, blobs, BlobMotion::Drift(13.0), fx);
            }
            painter.rect_filled(Rect::from_min_size(rect.min, vec2(rect.width(), shape.border_subtle)), 0.0, t.border);
        }
        Floating::Toast | Floating::PermissionCard => {
            let toast = kind == Floating::Toast;
            let r = if toast { shape.pill_radius(32.0).max(card_r) } else { card_r };
            let shadows = paper_shadow(16.0).unwrap_or_else(|| {
                if toast {
                    vec![BoxShadow::new(0.0, 10.0, 30.0, 0.0, black(0.4))]
                } else {
                    vec![BoxShadow::new(0.0, 10.0, 34.0, 0.0, black(0.36)), BoxShadow::new(0.0, 0.0, 32.0, 0.0, alpha(t.warning, 0.26))]
                }
            });
            box_shadows(painter, rect, r, &shadows);
            let ring_w = bw.max(1.5);
            if shape.paper_trim {
                let frame = if toast { t.border_strong } else { t.warning };
                ring(painter, rect, r, ring_w, |_| frame);
            } else if toast {
                gradient_border(painter, rect, r, ring_w, 120.0, &[(0.0, t.agent[0]), (1.0, t.agent[1])]);
            } else {
                gradient_border(painter, rect, r, ring_w, 120.0, &[(0.0, t.warning), (0.6, t.danger), (1.0, t.tone_search)]);
            }
            let (pr, pc) = padding_box(rect, r, ring_w);
            let highlight = use_glass.then_some(white(if toast { 0.22 } else { 0.16 }));
            glass(painter, pr, pc, &Glass { highlight, frost: use_frost, ..Glass::new(Fill::Solid(t.glass_strong)) }, fx);
            if use_glass {
                menu_blobs(painter, pr, pc, blobs, BlobMotion::Drift4(if toast { 11.0 } else { 13.0 }), fx);
            }
        }
        Floating::UsageNotice { tone } => {
            let stops = [(0.0, alpha(tone, 0.18)), (1.0, alpha(t.tone_edit_2, 0.10))];
            glass(painter, rect, card_r, &Glass { border: Some((bw, color_mix(tone, 0.45, t.border))), frost: use_frost, ..Glass::new(Fill::Solid(t.glass_strong)) }, fx);
            let (pr, pc) = padding_box(rect, card_r, bw);
            fill_rrect(painter, pr, pc, Fill::Linear(120.0, &stops));
        }
        Floating::UnavailableCallout | Floating::EditorHomeCard => {
            let callout = kind == Floating::UnavailableCallout;
            let (fill, border) = if callout { (t.glass, color_mix(t.warning, 0.36, t.border)) } else { (t.glass_strong, t.border_strong) };
            glass(painter, rect, card_r, &Glass { border: Some((bw, border)), ..Glass::new(Fill::Solid(fill)) }, fx);
            if use_glass {
                let (pr, pc) = padding_box(rect, card_r, bw);
                decor_blobs(painter, pr, pc, blobs, fx);
            }
        }
    }
}

/// `.modal-sheet-top`: the sticky Settings header.
pub fn sheet_header(painter: &Painter, rect: Rect, env: &Env<'_>) {
    let Env { t, .. } = *env;
    let shape = t.shape;
    let c = Corners::top(shape.sheet_radius);
    let fill = if t.fx.black_hole {
        Color32::from_rgb(5, 5, 8)
    } else if shape.paper_trim {
        t.glass
    } else {
        color_mix(t.glass_strong, 0.4, t.bg)
    };
    fill_rrect(painter, rect, c, Fill::Solid(fill));
    let bw = shape.border_subtle;
    painter.rect_filled(Rect::from_min_max(pos2(rect.left(), rect.bottom() - bw), rect.max), 0.0, if shape.paper_trim { t.border_strong } else { t.border });
}

/// Frosted work area with a contrast-preserving wash over the backdrop texture.
/// Acrux: `colour` is the work area's surface (mobile's `work_area_colors`), `border` the
/// theme border. The wash alphas match Orbit's `fx::work_surface`; change both together.
pub fn work_surface(painter: &Painter, rect: Rect, colour: Color32, border: Color32, frost: Option<Frost>, fx: Fx) {
    let shape = surface_style(painter);
    let use_glass = shape.glass_strength > 0.05;
    let surface = if use_glass {
        alpha(colour, if frost.is_some() && fx.full() { 0.74 } else { 0.77 })
    } else {
        alpha(colour, 0.94)
    };
    glass(painter, rect, shape.card_radius, &Glass {
        border: Some((shape.border_subtle, border)),
        frost: if use_glass { frost } else { None },
        ..Glass::new(Fill::Solid(surface))
    }, fx);
}

pub(crate) fn surface_style(painter: &Painter) -> crate::ui::look::SurfaceStyle {
    crate::ui::style::Current::of(painter.ctx())
        .map(|c| c.t.surface)
        .unwrap_or_else(|| crate::ui::look::SurfaceStyle::for_theme(ThemeMode::Dark))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cubic_bezier_matches_css() {
        assert!((Ease::LINEAR.y(0.3) - 0.3).abs() < 1e-6);
        // ease-in-out is symmetric and passes through the middle
        assert!((Ease::IN_OUT.y(0.5) - 0.5).abs() < 1e-3);
        assert!((Ease::IN_OUT.y(0.25) + Ease::IN_OUT.y(0.75) - 1.0).abs() < 1e-3);
        // the float-in spring overshoots
        let peak = (1..100).map(|i| Ease::FLOAT.y(i as f32 / 100.0)).fold(0.0, f32::max);
        assert!(peak > 1.0, "{peak}");
        assert_eq!(Ease::FLOAT.y(1.0), 1.0);
    }

    #[test]
    fn cycles_follow_css_delays_and_alternate() {
        // orbit-spin 11s with -2.3s delay: at t = 0 it is 2.3 s in
        assert!((cycle(0.0, 11.0, -2.3, false) - 2.3 / 11.0).abs() < 1e-6);
        // alternate: the second iteration runs backwards
        assert!((cycle(13.0 + 3.0, 13.0, 0.0, true) - (1.0 - 3.0 / 13.0)).abs() < 1e-5);
        let v = keyframes(0.5, &[(0.0, [8.0]), (0.5, [-6.0]), (1.0, [2.0])], Ease::IN_OUT);
        assert_eq!(v, [-6.0]);
    }

    #[test]
    fn linear_gradient_slices_cover_the_shape() {
        let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(200.0, 60.0));
        let stops = [(0.0, Color32::RED), (0.5, Color32::GREEN), (1.0, Color32::BLUE)];
        let lin = Linear { area: rect, angle: 90.0, stops: &stops };
        assert!((lin.t(rect.left_center()) - 0.0).abs() < 1e-4);
        assert!((lin.t(rect.right_center()) - 1.0).abs() < 1e-4);
        let mut mesh = Mesh::default();
        lin.fill(&mut mesh, &rrect_path(rect, 14.0));
        // the three bands' areas add up to the rounded rect's area
        let area: f32 = mesh
            .triangles()
            .map(|[a, b, c]| {
                let (a, b, c) = (mesh.vertices[a as usize].pos, mesh.vertices[b as usize].pos, mesh.vertices[c as usize].pos);
                ((b - a).x * (c - a).y - (b - a).y * (c - a).x).abs() / 2.0
            })
            .sum();
        let expected = 200.0 * 60.0 - (4.0 - std::f32::consts::PI) * 14.0 * 14.0;
        assert!((area - expected).abs() < expected * 0.01, "{area} vs {expected}");
        // the middle of the box is the middle stop
        assert_eq!(lin.at(lin.t(rect.center())), Color32::GREEN);
    }

    #[test]
    fn shadows_fade_out_and_stay_outside() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 40.0));
        let mut mesh = Mesh::default();
        shadow_mesh(&mut mesh, rect, 14.0.into(), &BoxShadow::new(0.0, 16.0, 46.0, 0.0, Color32::from_black_alpha(115)), 0.4);
        assert!(!mesh.is_empty());
        for v in &mesh.vertices {
            assert!(sd_rrect(v.pos, rect, 14.0.into()) > -0.01, "vertex inside the box");
        }
        // the outermost ring is (almost) transparent
        let far = mesh.vertices.iter().filter(|v| sd_rrect(v.pos, rect, 14.0.into()) > 80.0).map(|v| v.color.a()).max().unwrap_or(0);
        assert!(far <= 2, "{far}");
        // a thin 2 px line's glow peaks well below its colour (blurred)
        assert!(blurred(pos2(50.0, 1.0), Rect::from_min_size(Pos2::ZERO, vec2(100.0, 2.0)), 0.0.into(), 5.0) < 0.3);
    }

    #[test]
    fn presence_enters_exits_and_unmounts() {
        let ctx = Context::default();
        let id = Id::unique("p");
        let frame = |time: f64, open: bool| {
            let mut out = None;
            let raw = egui::RawInput { time: Some(time), ..Default::default() };
            let mut o = ctx.run_pass(raw, |ctx| out = Some(presence(ctx, id, open, Motion::Float)));
            o.textures_delta.clear();
            out.unwrap()
        };
        let a = frame(0.0, true);
        assert!(a.mounted && a.opacity < 0.05 && (a.offset.y - 16.0).abs() < 0.1);
        let b = frame(0.3, true);
        assert_eq!((b.opacity, b.offset.y, b.scale), (1.0, 0.0, 1.0));
        let c = frame(0.4, false);
        assert!(c.mounted && c.exiting);
        let d = frame(0.5, false);
        assert!(d.mounted && d.offset.y > 0.0 && d.opacity < 1.0);
        let e = frame(0.7, false);
        assert!(!e.mounted);
    }

    #[test]
    fn fast_parks_decor_on_frame_zero() {
        let fast = Fx::at(5.0, Effects::Fast);
        assert_eq!(fast.deco(), 0.0);
        assert_eq!(fx_pulse(fast), 0.0);
        assert_eq!(Fx::at(5.0, Effects::Full).deco(), 5.0);
    }

    #[test]
    fn edge_stops_are_periodic() {
        let a = [Color32::RED, Color32::GREEN, Color32::BLUE];
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(100.0, 2.0));
        for ph in [0.0, 0.3, 0.75] {
            let stops = edge_stops(a, ph, 1.0);
            let lin = Linear { area: rect, angle: 90.0, stops: &stops };
            // one period per box: both ends show the same colour
            assert_eq!(lin.at(0.0), lin.at(1.0), "phase {ph}");
        }
    }
}
