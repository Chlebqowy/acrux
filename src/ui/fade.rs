//! The colour fade on agent and theme switches. Orbit mobile springs its colours when the agent
//! changes (`backdrop::Backdrop::set`, a critically damped spring at ω = 12); Acrux does the same
//! for the engine, the theme and the agent-colours switch. A switch mid-fade starts from the
//! colours on screen at that moment, so nothing jumps.

use super::style::Tokens;
use crate::orbit::backend::BackendKind;
use crate::orbit::config::ThemeMode;

/// Spring rate (Orbit mobile's `fx::DEFAULT_OMEGA`).
const OMEGA: f64 = 12.0;
/// ω·t where the spring counts as settled (under 1 % left): about 0.58 s.
const SETTLED: f64 = 7.0;

/// What a palette is: switching either part fades.
pub type FadeKey = (ThemeMode, Option<BackendKind>);

/// Progress of a critically damped spring released `secs` ago (0 → 1, ease-out, no overshoot).
pub fn spring(secs: f64) -> f32 {
    let x = (secs.max(0.0) * OMEGA).min(SETTLED);
    if x >= SETTLED { 1.0 } else { (1.0 - (1.0 + x) * (-x).exp()) as f32 }
}

struct Start {
    at: f64,
    tokens: Tokens,
    agents: Vec<Tokens>,
}

/// Fades the shown tokens (the active palette plus each agent's own, for tiles and tags)
/// towards the targets whenever the [`FadeKey`] changes.
#[derive(Default)]
pub struct ColorFade {
    key: Option<FadeKey>,
    start: Option<Start>,
}

impl ColorFade {
    /// One frame: sets `tokens`/`agents` to their colours at `now` on the way to the targets.
    /// Returns whether a fade is still running (keep repainting). The first call snaps.
    pub fn step(
        &mut self,
        now: f64,
        key: FadeKey,
        (tokens, agents): (&mut Tokens, &mut [Tokens]),
        (target, target_agents): (Tokens, Vec<Tokens>),
    ) -> bool {
        if self.key.is_some_and(|k| k != key) {
            self.start = Some(Start { at: now, tokens: tokens.clone(), agents: agents.to_vec() });
        }
        self.key = Some(key);
        let k = self.start.as_ref().map_or(1.0, |s| spring(now - s.at));
        match &self.start {
            Some(s) if k < 1.0 => {
                *tokens = s.tokens.lerp(&target, k);
                for ((shown, from), to) in agents.iter_mut().zip(&s.agents).zip(&target_agents) {
                    *shown = from.lerp(to, k);
                }
                true
            }
            _ => {
                self.start = None;
                *tokens = target;
                for (shown, to) in agents.iter_mut().zip(target_agents) {
                    *shown = to;
                }
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orbit::theme::Theme;

    fn build(mode: ThemeMode, world: Option<BackendKind>) -> (Tokens, Vec<Tokens>) {
        let theme = Theme::load(mode);
        (Tokens::build(&theme, world, 0.0, 1.0), vec![Tokens::build(&theme, Some(BackendKind::Codex), 0.0, 1.0)])
    }

    #[test]
    fn spring_eases_out_and_settles() {
        assert_eq!(spring(0.0), 0.0);
        assert!(spring(0.1) > 0.3 && spring(0.1) < spring(0.2));
        assert_eq!(spring(0.6), 1.0);
    }

    #[test]
    fn switches_fade_and_retarget_from_what_is_shown() {
        let mut fade = ColorFade::default();
        let (mut tokens, mut agents) = build(ThemeMode::Dark, Some(BackendKind::Claude));
        let dark_claude = build(ThemeMode::Dark, Some(BackendKind::Claude));
        // the first frame snaps
        assert!(!fade.step(0.0, (ThemeMode::Dark, Some(BackendKind::Claude)), (&mut tokens, &mut agents), dark_claude.clone()));
        assert_eq!(tokens, dark_claude.0);

        // engine switch: halfway colours, the tiles stay put (same theme)
        let agy = build(ThemeMode::Dark, Some(BackendKind::Agy));
        let key = (ThemeMode::Dark, Some(BackendKind::Agy));
        assert!(fade.step(1.0, key, (&mut tokens, &mut agents), agy.clone()));
        assert!(fade.step(1.1, key, (&mut tokens, &mut agents), agy.clone()));
        assert_ne!(tokens.accent, dark_claude.0.accent);
        assert_ne!(tokens.accent, agy.0.accent);
        assert_eq!(agents, agy.1);

        // theme switch mid-fade: starts from the mixed colours, tiles fade too
        let shown = tokens.clone();
        let light = build(ThemeMode::Light, Some(BackendKind::Agy));
        let key = (ThemeMode::Light, Some(BackendKind::Agy));
        assert!(fade.step(1.15, key, (&mut tokens, &mut agents), light.clone()));
        assert_eq!(tokens.bg, shown.bg);
        assert!(fade.step(1.3, key, (&mut tokens, &mut agents), light.clone()));
        assert_ne!(agents, light.1);
        assert!(!fade.step(2.0, key, (&mut tokens, &mut agents), light.clone()));
        assert_eq!((tokens, agents), light);
    }
}
