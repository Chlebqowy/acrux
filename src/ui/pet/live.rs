//! What the spirit is feeling and doing right now. Local only: it watches the tabs' state and the
//! pointer, and never talks to an agent.
use super::Pet;
use crate::orbit::companion;
use crate::orbit::state::{StreamItem, TURN_CANCELLED};
use crate::ui::{Tab, fx::Fx};
use egui::{Context, Rect, Vec2, vec2};
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Mood {
    #[default]
    Idle,
    Typing,
    Working,
    /// An agent in some tab wants an answer.
    Waiting,
    Happy,
    Petted,
    Sad,
    Asleep,
    Held,
}

/// Small unprompted things it does while idle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Antic {
    Spin,
    Hop,
    Stretch,
    Sneeze,
}

const ANTIC_SECS: f64 = 1.4;
const CELEBRATES: u8 = 1;
const NAPS: u8 = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct TabWork {
    id: u64,
    working: bool,
    waiting: bool,
    failed: bool,
    /// Stopped by the user or replaced by a new conversation: nothing to celebrate.
    stopped: bool,
    /// When its agent last wrote a comment.
    said_at: Option<Instant>,
}

/// One frame's drawing input.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Pose {
    pub mood: Mood,
    /// Idle motion and stardust clocks; integrated, so a change of mood never makes them jump.
    pub phase: f32,
    pub orbit: f32,
    /// 0..1 through a passing reaction.
    pub progress: f32,
    pub antic: Option<(Antic, f32)>,
    /// Where it looks (-1..1 per axis); `None` = glancing around.
    pub look: Option<Vec2>,
    pub droop: f32,
    pub swing: f32,
    /// -1 gloomy .. 1 cheerful.
    pub spirits: f32,
}

/// A comment on its way to the screen.
#[derive(Debug)]
struct Bubble {
    text: String,
    heard: f64,
    /// Its time runs from when there was room to show it.
    shown: Option<f64>,
}

/// A comment nobody could see for this long is old news.
const STALE_SECS: f64 = 120.;

#[derive(Debug, Default)]
pub(crate) struct Live {
    started: bool,
    time: f64,
    tabs: Vec<TabWork>,
    draft: (u64, usize),
    typed_at: Option<f64>,
    last_input: f64,
    /// A passing reaction: mood, start, length.
    reaction: Option<(Mood, f64, f64)>,
    pub(super) held: bool,
    pose: Pose,
    /// Centre on screen, and the stage it was measured in.
    pub(super) at: Option<egui::Pos2>,
    pub(super) stage: Option<Rect>,
    /// Since when its chosen spot has been free of text.
    pub(super) clear_since: Option<f64>,
    bubble: Option<Bubble>,
    said: Option<String>,
    /// A comment was asked for and no prompt has carried the request yet.
    asking: bool,
    ask_after: f64,
}

fn unit(score: u8) -> f32 {
    score.min(100) as f32 / 100.
}

impl Live {
    /// Once per frame, whether or not the spirit is on screen.
    pub(crate) fn observe(&mut self, ctx: &Context, pet: &Pet, tabs: &[Tab], focused: usize) {
        let fx = Fx::of(ctx);
        let mut comment = None;
        let work: Vec<_> = tabs
            .iter()
            .filter_map(|tab| {
                let s = tab.state()?;
                let said_at = s.companion_comment.as_ref().map(|(_, at)| *at);
                let known = self.tabs.iter().find(|old| old.id == tab.id);
                if let Some((text, at)) = &s.companion_comment
                    && known.is_some_and(|old| old.said_at != Some(*at))
                {
                    comment = Some(text.clone());
                }
                Some(TabWork {
                    said_at,
                    id: tab.id,
                    working: s.turn_active,
                    waiting: s.pending_permission.is_some(),
                    failed: s.error_banner.is_some() || s.token_limit_error.is_some(),
                    stopped: match s.items.last() {
                        Some(StreamItem::SystemNote { text, .. }) => text == TURN_CANCELLED,
                        last => last.is_none(),
                    },
                })
            })
            .collect();
        let draft = tabs.get(focused).map_or((0, 0), |tab| (tab.id, tab.draft.len()));
        let input = ctx.input(|i| !i.events.is_empty());
        self.step(pet, fx, work, draft, input);
        if let Some(text) = comment.filter(|_| pet.comments) {
            self.hear(text);
        }
        self.ask(pet);
        // Fast mode has no frame loop to end a reaction.
        if !fx.full()
            && let Some((_, start, len)) = self.reaction
        {
            let left = (start + len - fx.time).max(0.);
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
        }
    }

    fn step(&mut self, pet: &Pet, fx: Fx, tabs: Vec<TabWork>, draft: (u64, usize), input: bool) {
        let now = fx.time;
        let [energy, .., optimism, _, _] = pet.scores.map(unit);
        let rest = (optimism - 0.5) * 0.5;
        if !self.started {
            self.started = true;
            (self.time, self.last_input, self.draft) = (now, now, draft);
            self.pose.spirits = rest;
        }
        let elapsed = (now - self.time).max(0.) as f32;
        self.time = now;
        // Moods fade over minutes, also while the window sat unfocused.
        self.pose.spirits += (rest - self.pose.spirits) * (1. - (-elapsed / 400.).exp());

        for tab in &tabs {
            let was = self.tabs.iter().find(|old| old.id == tab.id);
            if was.is_some_and(|old| old.working) && !tab.working {
                if tab.failed {
                    self.cheer(-0.5 + 0.25 * optimism);
                    self.react(Mood::Sad, 6.);
                } else if !tab.stopped {
                    let party = if pet.quirks.contains(&CELEBRATES) { 2. } else { 1. };
                    self.cheer(0.25);
                    self.react(Mood::Happy, party * (1.6 + f64::from(energy)));
                }
            }
        }
        self.tabs = tabs;
        // Switching tabs changes the draft too; only edits in the same tab are typing.
        if draft != self.draft {
            if draft.0 == self.draft.0 {
                self.typed_at = Some(now);
            }
            self.draft = draft;
        }
        if input || self.held {
            self.last_input = now;
        }
        if self.reaction.is_some_and(|(_, start, len)| now >= start + len) {
            self.reaction = None;
        }

        let quiet = now - self.last_input;
        let working = self.tabs.iter().any(|tab| tab.working);
        let patience = if working && pet.quirks.contains(&NAPS) {
            25.
        } else if working {
            f64::INFINITY
        } else {
            90. + 90. * f64::from(energy)
        };
        let mood = match self.reaction {
            _ if self.held => Mood::Held,
            Some((Mood::Petted, ..)) => Mood::Petted,
            _ if self.tabs.iter().any(|tab| tab.waiting) => Mood::Waiting,
            Some((mood, ..)) => mood,
            _ if self.typed_at.is_some_and(|at| now - at < 1.5) => Mood::Typing,
            _ if quiet > patience => Mood::Asleep,
            _ if working => Mood::Working,
            _ => Mood::Idle,
        };

        let p = &mut self.pose;
        p.mood = mood;
        p.progress = match self.reaction {
            Some((reacting, start, len)) if reacting == mood => ((now - start) / len) as f32,
            _ => 0.,
        };
        p.antic = (fx.full() && mood == Mood::Idle).then(|| antic(now, pet)).flatten();
        let droop = match mood {
            Mood::Sad => 1.,
            Mood::Asleep => 0.8,
            _ => 0.,
        };
        if fx.full() {
            // A long gap (unfocused window) continues from the pose it stopped in.
            let dt = elapsed.min(0.1);
            let (pace, orbit) = match mood {
                Mood::Asleep => (0.35, 0.3),
                Mood::Sad => (0.5, 0.4),
                Mood::Working => (1.15, 3.),
                Mood::Happy | Mood::Petted => (1.3, 2.5),
                _ => (1., 1.),
            };
            let speed = dt * (1. + energy * 1.8);
            p.phase += speed * pace;
            p.orbit += speed * orbit;
            p.droop += (droop - p.droop) * (1. - (-dt * 6.).exp());
            p.swing *= (-dt * 5.).exp();
        } else {
            (p.phase, p.orbit, p.droop, p.swing) = (0., 0., droop, 0.);
        }
    }

    /// Asks for a comment with the next prompt, then leaves the agent alone for a while.
    fn ask(&mut self, pet: &Pet) {
        if self.asking && !companion::is_waiting() {
            self.asking = false;
            self.ask_after = self.time + cooldown(pet);
        }
        // Hidden, nobody would see a comment.
        if !pet.comments || pet.hidden {
            self.withdraw();
        } else if !self.asking && self.time >= self.ask_after {
            let character = format!("{} {}.", pet.character(), self.feeling());
            companion::offer(companion::build_instruction(&pet.name, &character, &pet.language));
            self.asking = true;
        }
    }

    /// Takes back a request no prompt has carried, so that the next one is written afresh.
    pub(super) fn withdraw(&mut self) {
        if self.asking && companion::take().is_some() {
            self.asking = false;
        }
    }

    pub(super) fn hear(&mut self, text: String) {
        self.said = Some(text.clone());
        self.bubble = Some(Bubble { text, heard: self.time, shown: None });
        self.last_input = self.time;
    }

    pub(super) fn last_said(&self) -> Option<&str> {
        self.said.as_deref()
    }

    pub(super) fn hush(&mut self) {
        self.bubble = None;
    }

    /// The comment to show now, how visible it is, and the seconds it has left. Call only when
    /// there is room for it.
    pub(super) fn speech(&mut self, fx: Fx) -> Option<(String, f32, f64)> {
        let bubble = self.bubble.as_mut()?;
        let shown = match bubble.shown {
            Some(at) => at,
            None if fx.time - bubble.heard > STALE_SECS => {
                self.bubble = None;
                return None;
            }
            None => *bubble.shown.insert(fx.time),
        };
        let left = shown + 5. + bubble.text.chars().count() as f64 * 0.07 - fx.time;
        if left <= 0. {
            self.bubble = None;
            return None;
        }
        let fade = if fx.full() { (left.min(fx.time - shown) / 0.25).clamp(0., 1.) } else { 1. };
        Some((bubble.text.clone(), fade as f32, left))
    }

    fn react(&mut self, mood: Mood, secs: f64) {
        self.reaction = Some((mood, self.time, secs));
    }

    fn cheer(&mut self, by: f32) {
        self.pose.spirits = (self.pose.spirits + by).clamp(-1., 1.);
    }

    pub(super) fn pet(&mut self, pet: &Pet) {
        let affection = unit(pet.scores[7]);
        self.cheer(0.15 + 0.25 * affection);
        self.react(Mood::Petted, 1.8 + 1.6 * f64::from(affection));
        self.last_input = self.time;
    }

    pub(super) fn swing(&mut self, dx: f32) {
        self.pose.swing = (self.pose.swing + dx * 0.02).clamp(-0.7, 0.7);
    }

    /// The pose, looking at `pointer` when it is close to `center`, or down at the draft.
    pub(super) fn pose(&self, pet: &Pet, center: egui::Pos2, pointer: Option<egui::Pos2>) -> Pose {
        let reach = 120. + 160. * unit(pet.scores[1]);
        let near = pointer
            .map(|p| p - center)
            .filter(|d| d.length() < reach)
            .map(|d| d / d.length().max(40.));
        let look = match self.pose.mood {
            Mood::Typing => Some(vec2(-0.7, 0.8)),
            Mood::Waiting => Some(Vec2::ZERO),
            Mood::Asleep | Mood::Held => None,
            _ => near,
        };
        Pose { look, ..self.pose }
    }

    pub(super) fn feeling(&self) -> &'static str {
        match self.pose.mood {
            Mood::Petted => "Feeling loved",
            Mood::Waiting => "Waiting for your answer",
            Mood::Working => "Watching the agent work",
            _ if self.pose.spirits > 0.35 => "Feeling cheerful",
            _ if self.pose.spirits < -0.25 => "Feeling a little down",
            _ => "Feeling content",
        }
    }
}

/// Seconds between requests: 4 minutes for a chatterbox, 14 for a quiet one.
fn cooldown(pet: &Pet) -> f64 {
    60. * (14. - 10. * f64::from(unit(pet.scores[6])))
}

/// Which antic, if any, plays at `now`. A pure function of the clock, so it needs no timers.
fn antic(now: f64, pet: &Pet) -> Option<(Antic, f32)> {
    let every = 34. - 20. * f64::from(unit(pet.scores[0]));
    let slot = (now / every).floor();
    let into = now - slot * every - every * 0.5;
    if !(0. ..ANTIC_SECS).contains(&into) {
        return None;
    }
    let roll = (slot as u64).wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32;
    let antic = match roll % 4 {
        0 => Antic::Spin,
        1 => Antic::Hop,
        2 => Antic::Stretch,
        _ => Antic::Sneeze,
    };
    Some((antic, (into / ANTIC_SECS) as f32))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::fx::Effects;

    fn work(working: bool, waiting: bool, failed: bool) -> Vec<TabWork> {
        vec![TabWork { id: 1, working, waiting, failed, ..Default::default() }]
    }
    fn pet() -> Pet {
        Pet { quirks: [0, 2], ..Pet::roll([128; 11]) }
    }
    fn step(live: &mut Live, at: f64, tabs: Vec<TabWork>, draft: (u64, usize), input: bool) -> Mood {
        live.step(&pet(), Fx::at(at, Effects::Full), tabs, draft, input);
        live.pose.mood
    }

    #[test]
    fn moods_follow_the_agent() {
        let mut l = Live::default();
        assert_eq!(step(&mut l, 0., work(false, false, false), (1, 0), true), Mood::Idle);
        assert_eq!(step(&mut l, 1., work(true, false, false), (1, 0), false), Mood::Working);
        assert_eq!(step(&mut l, 2., work(true, true, false), (1, 0), false), Mood::Waiting);
        let before = l.pose.spirits;
        assert_eq!(step(&mut l, 3., work(false, false, false), (1, 0), false), Mood::Happy);
        assert!(l.pose.spirits > before);
        assert_eq!(step(&mut l, 9., work(false, false, false), (1, 0), false), Mood::Idle);
        step(&mut l, 9.5, work(true, false, false), (1, 0), false);
        let stopped = vec![TabWork { id: 1, stopped: true, ..Default::default() }];
        assert_eq!(step(&mut l, 9.8, stopped, (1, 0), false), Mood::Idle);
        step(&mut l, 10., work(true, false, false), (1, 0), false);
        assert_eq!(step(&mut l, 11., work(false, false, true), (1, 0), false), Mood::Sad);
        l.pet(&pet());
        assert_eq!(step(&mut l, 11.1, work(false, false, true), (1, 0), false), Mood::Petted);
    }

    #[test]
    fn typing_counts_only_in_the_same_tab_and_silence_brings_sleep() {
        let mut l = Live::default();
        step(&mut l, 0., work(false, false, false), (1, 0), true);
        assert_eq!(step(&mut l, 1., work(false, false, false), (2, 9), true), Mood::Idle);
        assert_eq!(step(&mut l, 2., work(false, false, false), (2, 10), true), Mood::Typing);
        assert_eq!(step(&mut l, 400., work(false, false, false), (2, 10), false), Mood::Asleep);
        assert_eq!(step(&mut l, 401., work(false, false, false), (2, 10), true), Mood::Idle);
    }

    /// The only test that uses the process-wide request.
    #[test]
    fn it_asks_only_when_allowed_and_then_waits() {
        let mut l = Live::default();
        let mut pet = pet();
        l.ask(&pet);
        assert!(!companion::is_waiting());
        pet.comments = true;
        l.ask(&pet);
        assert!(companion::take().unwrap().contains(&pet.name));
        l.ask(&pet);
        l.time = cooldown(&pet) - 1.;
        l.ask(&pet);
        assert!(!companion::is_waiting());
        l.time += 2.;
        l.ask(&pet);
        assert!(companion::is_waiting());
        pet.hidden = true;
        l.ask(&pet);
        assert!(!companion::is_waiting());
        (pet.hidden, pet.comments) = (false, false);
        l.ask(&pet);
        assert!(!companion::is_waiting());
    }

    #[test]
    fn a_comment_shows_for_a_while_unless_it_is_stale() {
        let at = |time| Fx::at(time, Effects::Full);
        let mut l = Live::default();
        l.hear("Neat.".into());
        assert_eq!(l.speech(at(60.)).unwrap().0, "Neat.");
        assert_eq!(l.speech(at(62.)).unwrap().1, 1.);
        assert!(l.speech(at(70.)).is_none());
        assert_eq!(l.last_said(), Some("Neat."));
        l.hear("Late.".into());
        assert!(l.speech(at(500.)).is_none());
    }

    #[test]
    fn fast_mode_keeps_the_expression_without_motion() {
        let mut l = Live::default();
        l.step(&pet(), Fx::at(0., Effects::Fast), work(true, false, false), (1, 0), true);
        l.step(&pet(), Fx::at(1., Effects::Fast), work(false, false, false), (1, 0), false);
        assert_eq!(l.pose.mood, Mood::Happy);
        assert_eq!((l.pose.phase, l.pose.orbit, l.pose.antic), (0., 0., None));
    }
}
