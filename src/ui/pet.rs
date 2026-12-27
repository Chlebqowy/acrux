//! Global star spirit. Profile uses the Orbit seasonal modal layout via snow_modal.
pub(crate) mod chat;
pub(crate) mod live;
mod paint;
use egui::{Context, Id, Rect, Sense, UiBuilder, vec2};

use crate::ui::Acrux;
use crate::ui::flags::Flag;
use crate::ui::fx::{self, Env, Floating, Fx};
use crate::ui::icons::Icon;
use crate::ui::menus::settings::kit;

use crate::ui::tool::{Category, tone};
use crate::ui::widgets::Btn;

const MODAL_W: f32 = 380.0;
const MODAL_PAD: f32 = 16.0;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Pet {
    name: String,
    scores: [u8; 8],
    quirks: [u8; 2],
    #[serde(default)]
    species: Species,
    /// Where the user put it in the conversation, 0..1 of the room it has; unset = the corner.
    #[serde(default)]
    place: Option<[f32; 2]>,
    /// The user agreed to comments, which use a little of the agent's allowance.
    #[serde(default)]
    comments: bool,
    /// What it comments in, in the user's words; blank = the conversation's language.
    #[serde(default)]
    language: String,
    /// Kept out of the conversation; `/pet` still opens the profile.
    #[serde(default)]
    hidden: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
enum Species {
    #[default]
    StarSpirit,
}
impl Species {
    fn scores(self, seed: [u8; 8]) -> [u8; 8] {
        let mut scores = seed.map(|n| (u32::from(n) * 100 / 255) as u8);
        // Curve the distribution without ruling out either extreme.
        let affinities = match self {
            Self::StarSpirit => [1, 5],
        }; // curiosity, optimism
        for index in affinities {
            let x = u32::from(seed[index]);
            scores[index] = ((x * 100 + x * (255 - x) * 75 / 255) / 255) as u8;
        }
        scores
    }
}
const QUIRKS: [&str; 6] = [
    "Chases terminal cursors",
    "Celebrates green builds",
    "Distrusts regexes",
    "Naps during compilation",
    "Loves deleting code",
    "Fears merge conflicts",
];
const TRAITS: [(&str, &str); 8] = [
    ("Sleepy", "Energetic"),
    ("Reserved", "Curious"),
    ("Shy", "Bold"),
    ("Serious", "Playful"),
    ("Restless", "Patient"),
    ("Sceptical", "Optimistic"),
    ("Quiet", "Talkative"),
    ("Independent", "Cuddly"),
];
/// Quick picks: flag, label, and what goes into the text field.
const LANGUAGES: [(Option<Flag>, &str, &str); 14] = [
    (None, "Same as chat", ""),
    (Some(Flag::UnitedStates), "English (US)", "American English"),
    (Some(Flag::UnitedKingdom), "English (UK)", "British English"),
    (Some(Flag::Poland), "Polski", "Polish"),
    (Some(Flag::Germany), "Deutsch", "German"),
    (Some(Flag::France), "Français", "French"),
    (Some(Flag::Italy), "Italiano", "Italian"),
    (Some(Flag::Spain), "Español (España)", "European Spanish"),
    (Some(Flag::Mexico), "Español (México)", "Mexican Spanish"),
    (Some(Flag::Portugal), "Português (Portugal)", "European Portuguese"),
    (Some(Flag::Brazil), "Português (Brasil)", "Brazilian Portuguese"),
    (Some(Flag::China), "简体中文", "Simplified Chinese"),
    (Some(Flag::Taiwan), "繁體中文", "Traditional Chinese"),
    (Some(Flag::Pig), "Pig Latin", "Pig Latin"),
];
const COMMENTS_HINT: &str = "Uses extra agent usage: every few minutes, one of your messages also asks your current agent for a one-line comment. No separate requests.";
impl Pet {
    pub(super) fn roll(bytes: [u8; 11]) -> Self {
        let name = ["Pip", "Vesper", "Nova", "Io", "Mira", "Sol"][bytes[8] as usize % 6].into();
        let a = bytes[9] % 6;
        let b = (a + 1 + bytes[10] % 5) % 6;
        let species = Species::StarSpirit;
        Self {
            name,
            scores: species.scores(bytes[..8].try_into().unwrap()),
            quirks: [a, b],
            species,
            place: None,
            comments: false,
            language: String::new(),
            hidden: false,
        }
    }
    /// Its character for the agent that writes its comments: only what stands out.
    fn character(&self) -> String {
        let parts: Vec<String> = TRAITS
            .into_iter()
            .zip(self.scores)
            .filter_map(|((lo, hi), v)| {
                let (word, strength) = if v < 50 { (lo, 100 - v.min(100)) } else { (hi, v) };
                let much = match strength {
                    85.. => "very ",
                    65.. => "",
                    _ => return None,
                };
                Some(format!("{much}{}", word.to_lowercase()))
            })
            .collect();
        let nature = if parts.is_empty() { "even-tempered".into() } else { parts.join(", ") };
        format!("{nature}. Quirks: {}.", self.habits().to_lowercase().replace(". ", ", "))
    }
    fn personality(&self) -> String {
        let mut parts = Vec::new();
        for ((lo, hi), v) in TRAITS.into_iter().zip(self.scores) {
            let v = v.min(100);
            parts.push(if v < 50 { format!("{lo} {}", 100 - v) } else { format!("{hi} {v}") });
        }
        parts.join(" · ")
    }
    fn habits(&self) -> String {
        self.quirks.map(|i| QUIRKS[i as usize % 6]).join(". ")
    }
}
pub(super) fn open(a: &mut Acrux) {
    if a.prefs.pet.is_none() {
        let mut seed = [0; 11];
        if getrandom::fill(&mut seed).is_err() {
            return;
        }
        a.prefs.pet = Some(Pet::roll(seed));
        a.prefs.save();
    }
    a.menus.pet_open = true;
}
pub fn profile(ctx: &Context, acrux: &mut Acrux) {
    if !acrux.menus.pet_open {
        return;
    }
    let Some(b) = acrux.prefs.pet.as_mut() else { return };
    let live = &mut acrux.menus.spirit;
    let t = acrux.tokens.clone();
    let env = Env { t: &t.fx, frost: acrux.frost, busy: false, launching: false, fx: Fx::of(ctx) };
    let screen = ctx.content_rect();
    let width = (screen.width() - 28.0).min(MODAL_W);
    let h_mem = Id::unique("acrux-pet-modal-height");
    let prev_h: Option<f32> = ctx.data(|d| d.get_temp(h_mem));

    let mut done = false;
    let modal = egui::Modal::new(Id::unique("acrux-pet-modal"))
        .backdrop_color(t.fx.scrim)
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            ui.set_width(width);
            let top_left = ui.cursor().min;
            if let Some(h) = prev_h {
                let rect = Rect::from_min_size(top_left, vec2(width, h));
                fx::floating(ui.painter(), rect, Floating::WorkspacePopover, &env);
            }
            let inner = Rect::from_min_size(
                top_left + vec2(MODAL_PAD, MODAL_PAD),
                vec2(width - MODAL_PAD * 2.0, 10_000.0),
            );
            let mut body_ui = ui.new_child(UiBuilder::new().max_rect(inner));
            {
                let ui = &mut body_ui;
                ui.set_width(inner.width());
                ui.spacing_mut().item_spacing = vec2(8.0, 10.0);

                egui::ScrollArea::vertical().max_height((screen.height() - 120.).max(60.)).show(
                    ui,
                    |ui| {
                        kit::section_head(
                            ui,
                            tone(Category::Web, &t).0,
                            Icon::Spark,
                            "Star spirit",
                            "One companion across all tabs",
                            &t,
                        );
                        let (portrait, image) = ui.allocate_exact_size(
                            vec2(ui.available_width(), paint::SIZE),
                            Sense::hover(),
                        );
                        image.widget_info(|| {
                            let label = format!("{}, a star spirit", b.name);
                            egui::WidgetInfo::labeled(egui::Role::Image, true, label)
                        });
                        let pointer = ui.input(|i| i.pointer.hover_pos());
                        paint::draw(
                            ui,
                            b,
                            &t,
                            Rect::from_center_size(
                                portrait.center(),
                                egui::Vec2::splat(paint::SIZE),
                            ),
                            &live.pose(b, portrait.center(), pointer),
                        );
                        kit::input(ui, "pet-name", &mut b.name, "Name", kit::Input::Text, &t);
                        b.name = b.name.chars().take(24).collect();
                        kit::hint(ui, live.feeling(), &t);
                        if let Some(said) = live.last_said() {
                            kit::hint(ui, &format!("“{said}”"), &t);
                        }
                        kit::hint(ui, &b.personality(), &t);
                        kit::hint(ui, &b.habits(), &t);

                        let mut shown = !b.hidden;
                        kit::checkbox(ui, &mut shown, "Show in conversations", &t);
                        b.hidden = !shown;
                        if shown {
                            kit::checkbox(ui, &mut b.comments, "Comment on my work", &t);
                            kit::hint(ui, COMMENTS_HINT, &t);
                            if b.comments {
                                kit::field(ui, "Comment language", &t, |ui| {
                                    kit::row(ui, |ui| {
                                        for (flag, label, value) in LANGUAGES {
                                            let chosen = b.language.trim() == value;
                                            if kit::flag_pill(ui, flag, label, chosen, &t) {
                                                b.language = value.into();
                                            }
                                        }
                                    });
                                    kit::input(
                                        ui,
                                        "pet-language",
                                        &mut b.language,
                                        "Or type any other",
                                        kit::Input::Text,
                                        &t,
                                    )
                                });
                                b.language = b.language.chars().take(40).collect();
                            }
                        }
                    },
                );
                ui.horizontal(|ui| {
                    done = kit::button(ui, Btn::Primary, None, "Done", true, &t);
                    if kit::button(ui, Btn::Ghost, None, "Pet", true, &t) {
                        live.pet(b);
                    }
                });
            }
            let total_h = body_ui.min_rect().height() + MODAL_PAD * 2.0;
            ctx.data_mut(|d| d.insert_temp(h_mem, total_h));
            ui.allocate_exact_size(vec2(width, total_h), Sense::hover());
        });

    if done || modal.should_close() {
        if b.name.trim().is_empty() {
            b.name = "Pip".into();
        }
        // The next request carries the name and choice made here.
        live.withdraw();
        acrux.menus.pet_open = false;
        acrux.prefs.save();
    }
}
#[test]
fn random_profile_roundtrip() {
    for byte in 0..=255 {
        let b = Pet::roll([byte; 11]);
        assert_ne!(b.quirks[0], b.quirks[1]);
        assert_eq!(b, toml::from_str(&toml::to_string(&b).unwrap()).unwrap());
    }
}

#[test]
fn affinity_preserves_range_and_other_traits() {
    let scores = |n| Species::StarSpirit.scores([n; 8]);
    assert_eq!(scores(0), [0; 8]);
    assert_eq!(scores(255), [100; 8]);
    assert_eq!(scores(128), [50, 68, 50, 50, 50, 68, 50, 50]);
}
