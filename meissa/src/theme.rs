//! Acrux's theme (`acrux::orbit::theme`) with ratatui colours. Orbit Deck's theme used
//! `ratatui::style::Color` directly; Acrux's copy has its own RGB `Color`, so this mirror converts
//! every role once and wraps the helpers the UI calls.

use acrux::orbit::config::ThemeMode;
use acrux::orbit::state::AppState;
use acrux::orbit::theme as core;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;

pub use core::{blend, shift_hue};

/// ratatui colour of an Acrux colour.
pub fn tui(c: core::Color) -> Color {
    let (r, g, b) = c.rgb();
    Color::Rgb(r, g, b)
}

/// Acrux colour of a ratatui colour (non-RGB colours become black).
pub fn core_of(c: Color) -> core::Color {
    match c {
        Color::Rgb(r, g, b) => core::Color::Rgb(r, g, b),
        _ => core::Color::Rgb(0, 0, 0),
    }
}

pub fn rgb_color(rgb: (u8, u8, u8)) -> Color {
    Color::Rgb(rgb.0, rgb.1, rgb.2)
}

macro_rules! mirror {
    ($($field:ident),* $(,)?) => {
        /// Every colour role of [`core::Theme`] as a ratatui colour.
        #[derive(Debug, Clone)]
        pub struct Theme {
            pub mode: ThemeMode,
            $(pub $field: Color,)*
            pub ramp: (Color, Color),
            /// The Acrux theme this mirrors (for its helpers).
            pub core: core::Theme,
        }

        impl Theme {
            pub fn new(core: core::Theme) -> Self {
                Self {
                    mode: core.mode,
                    $($field: tui(core.$field),)*
                    ramp: (tui(core.ramp.0), tui(core.ramp.1)),
                    core,
                }
            }
        }
    };
}

mirror!(
    bg, surface, surface_alt, surface_raised, surface_code, surface_active, border, border_strong,
    text, text_secondary, text_muted, text_on_accent, accent, accent_strong,
    info, success, warning, danger, purple, violet, blue, bar_track, accent_end, diff_add_bg, diff_del_bg, warn_bg, danger_bg,
);

impl Theme {
    #[cfg(test)]
    pub fn load(mode: ThemeMode) -> Self {
        Self::new(core::Theme::load(mode))
    }

    pub fn color_to_rgb(c: Color, fallback: (u8, u8, u8)) -> (u8, u8, u8) {
        match c {
            Color::Rgb(r, g, b) => (r, g, b),
            _ => fallback,
        }
    }

    /// The breathing colours of the composer hairline while the agent works (Meissa's one
    /// animation): `(bg, fg, muted)` at `tick` (100 ms steps).
    pub fn thinking_bar_colors(&self, tick: u64) -> (Color, Color, Color) {
        let (a, b, c) = self.core.thinking_bar_colors(tick);
        (tui(a), tui(b), tui(c))
    }

    pub fn ramp_at(&self, i: usize, n: usize) -> Color {
        tui(self.core.ramp_at(i, n))
    }

    pub fn end_for(&self, bg: Color) -> Option<Color> {
        self.core.end_for(core_of(bg)).map(tui)
    }

    pub fn tint_pair(&self, c: Color) -> (Color, Color) {
        let (a, b) = self.core.tint_pair(core_of(c));
        (tui(a), tui(b))
    }

    pub fn row_bg_at(&self, i: usize, n: usize) -> Color {
        tui(self.core.row_bg_at(i, n))
    }

    /// Per-character gradient along the ramp (colour -> colour -> colour).
    pub fn gradient_spans(&self, text: &str, bold: bool, bg: Option<Color>) -> Vec<Span<'static>> {
        let n = text.chars().count();
        text.chars()
            .enumerate()
            .map(|(i, ch)| {
                let mut st = Style::default().fg(self.ramp_at(i, n));
                if bold {
                    st = st.add_modifier(Modifier::BOLD);
                }
                if let Some(bg) = bg {
                    st = st.bg(bg);
                }
                Span::styled(ch.to_string(), st)
            })
            .collect()
    }

    /// Progress bar spans: gradient filled part, muted empty part.
    pub fn gradient_bar(&self, width: usize, filled: usize) -> Vec<Span<'static>> {
        let filled = filled.min(width);
        let mut out: Vec<Span<'static>> =
            (0..filled).map(|i| Span::styled("█", Style::default().fg(self.ramp_at(i, width)))).collect();
        if width > filled {
            out.push(Span::styled("░".repeat(width - filled), Style::default().fg(self.bar_track)));
        }
        out
    }
}

use std::sync::atomic::{AtomicBool, Ordering};

static PER_AGENT_COLORS: AtomicBool = AtomicBool::new(true);

pub fn set_per_agent_colors(on: bool) {
    PER_AGENT_COLORS.store(on, Ordering::Relaxed);
}

/// The theme the UI draws `state` with: Meissa's chosen theme, coloured for its engine when enabled.
pub fn of(state: &AppState) -> Theme {
    if PER_AGENT_COLORS.load(Ordering::Relaxed) {
        Theme::new(state.theme.for_engine(state.backend))
    } else {
        Theme::new(state.theme.clone())
    }
}
