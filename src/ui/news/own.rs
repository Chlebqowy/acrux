//! What is new in Acrux itself, announced like the agents' news: one card at a time on any agent's
//! home screen, after that agent's own. A card goes away for good when it is used or closed, and
//! for everyone with the release in its `until`. Add a release's highlights here and drop the
//! ones that ran out.

use crate::orbit::backend::BackendKind;
use crate::orbit::news::{Action, News, Own, version_at_least};
use crate::ui::prefs::Prefs;
use crate::voice::hear;

struct Feature {
    id: &'static str,
    title: &'static str,
    body: &'static str,
    button: &'static str,
    /// The first release that doesn't announce it any more.
    until: [u32; 3],
    own: Own,
}

/// Highlights, the newest and most important first. Those of 1.2 stay through 1.3: 1.2.0 came out
/// before these cards.
const FEATURES: [Feature; 3] = [
    Feature {
        id: "acrux:pet",
        title: "Meet your star spirit",
        body: "A companion with a personality of its own. It reacts while your agents work, and you can pet it, drag it around or hide it. /pet opens it at any time.",
        button: "Meet it",
        until: [1, 4, 0],
        own: Own::Pet,
    },
    Feature {
        id: "acrux:voice",
        title: "Talk to your agents",
        body: "Dictate messages offline with /dictate, and have replies read aloud with /tts. Choose the speech model and language first.",
        button: "Set up speech",
        until: [1, 4, 0],
        own: Own::Voice,
    },
    Feature {
        id: "acrux:tasks",
        title: "Build, run and test",
        body: "Acrux runs your project's own commands without the agent: /task build, /task run and /task test.",
        button: "Got it",
        until: [1, 4, 0],
        own: Own::Tasks,
    },
];

/// The cards Acrux `version` has for this user, on `agent`'s home screen.
pub(super) fn cards(version: &str, agent: BackendKind, prefs: &Prefs) -> impl Iterator<Item = News> {
    let known = |own| match own {
        Own::Pet => prefs.pet.is_some(),
        Own::Voice => !hear::supported(),
        Own::Tasks => false,
    };
    FEATURES.iter().filter(move |f| !version_at_least(version, f.until) && !known(f.own)).map(move |f| News {
        id: f.id.into(),
        agent,
        title: f.title.into(),
        body: f.body.into(),
        button: f.button.into(),
        seen: false,
        action: Action::Own(f.own),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::pet::Pet;

    fn ids(version: &str, prefs: &Prefs) -> Vec<String> {
        cards(version, BackendKind::Claude, prefs).map(|n| n.id).collect()
    }

    #[test]
    fn the_pet_is_announced_until_the_release_after() {
        let prefs = Prefs::default();
        for version in ["1.2.0", "1.2.1", "1.3.0", "1.3.5"] {
            assert_eq!(ids(version, &prefs).first().map(String::as_str), Some("acrux:pet"), "{version}");
        }
        for version in ["1.4.0", "1.10.0", "2.0.0"] {
            assert!(!ids(version, &prefs).contains(&"acrux:pet".to_owned()), "{version}");
        }
    }

    #[test]
    fn who_has_a_pet_is_not_told_about_it() {
        let mut prefs = Prefs::default();
        prefs.pet = Some(Pet::roll([7; 11]));
        assert!(!ids("1.3.0", &prefs).contains(&"acrux:pet".to_owned()));
        assert!(ids("1.3.0", &prefs).contains(&"acrux:tasks".to_owned()));
    }
}
