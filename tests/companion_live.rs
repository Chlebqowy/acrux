//! The `/pet` companion's comments from a signed-in agent. Skipped unless asked for, because it
//! uses a little account quota: `ACRUX_LIVE_COMPANION=claude|agy cargo test --test companion_live
//! -- --nocapture`. Acrux's own state is kept in a temporary folder.

#[path = "../src/test_profile.rs"]
mod test_profile;

use std::time::{Duration, Instant};

use acrux::orbit::backend::{BackendKind, ResumeMode};
use acrux::orbit::companion;
use acrux::orbit::config::AppConfig;
use acrux::orbit::core::{self, Cmd, TabSpec};
use acrux::orbit::state::{AppState, StreamItem};

/// A companion's name, character and language.
type Companion = (&'static str, &'static str, &'static str);

const TURNS: [(&str, Option<Companion>); 4] = [
    (
        "In one or two sentences, what is wrong here? `fn avg(v: &[f32]) -> f32 { v.iter().sum::<f32>() / v.len() as f32 }`",
        Some(("Vesper", "very sceptical, serious, quiet. Quirks: distrusts regexes, naps during compilation. Feeling content.", "")),
    ),
    (
        "Read notes.txt in this folder and tell me in one sentence what it says.",
        Some(("Nova", "very playful, curious, energetic. Quirks: loves deleting code, celebrates green builds. Feeling cheerful.", "Pig Latin")),
    ),
    ("Odpowiedz jednym zdaniem: czym różni się Vec od tablicy w Rust?", Some(("Pip", "very cuddly, shy. Quirks: fears merge conflicts. Feeling a little down.", ""))),
    ("Thanks! Reply with just: done", None),
];

#[test]
fn a_signed_in_agent_writes_comments() {
    let Ok(agent) = std::env::var("ACRUX_LIVE_COMPANION") else { return };
    let real_home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    if test_profile::isolated(|cmd, _| {
        // The agent keeps its own sign-in.
        cmd.env_remove("CLAUDE_CONFIG_DIR").env_remove("XDG_DATA_HOME").env_remove("XDG_CONFIG_HOME");
        if let Some(home) = &real_home {
            cmd.env("HOME", home).env("USERPROFILE", home);
        }
        cmd.stderr(std::process::Stdio::inherit());
    }) {
        return;
    }
    let backend = if agent == "agy" { BackendKind::Agy } else { BackendKind::Claude };
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("notes.txt"), "Rename the parser before Friday.\n").unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let config = AppConfig { auto_sync_cloud: false, auto_sync_agent_setup: false, ..AppConfig::default() };
    let globals = core::demo_globals(&config, std::sync::Arc::new(|| {}));
    let cwd = folder.path().to_string_lossy().into_owned();
    let spec = TabSpec { backend, cwd, resume: ResumeMode::Fresh, demo: None };
    let tab = core::spawn_tab(rt.handle(), spec, config, globals);
    let wait = |what: &str, done: &dyn Fn(&AppState) -> bool| {
        let start = Instant::now();
        while !done(&tab.state()) {
            let s = tab.state();
            assert!(start.elapsed() < Duration::from_secs(60), "{what}: {:?}", s.error_banner);
            if let Some(request) = &s.pending_permission {
                tab.send(Cmd::Permission(request.card_id, vec!["allow_once"]));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    wait("session", &|s| s.session_id.is_some());
    let (mut asked, mut answered) = (0, 0);
    for (turn, (prompt, pet)) in TURNS.into_iter().enumerate() {
        let before = tab.state().items.len();
        let last = tab.state().companion_comment.as_ref().map(|(_, at)| *at);
        if let Some((name, character, language)) = pet {
            companion::offer(companion::build_instruction(name, character, language));
        }
        tab.send(Cmd::Submit(prompt.into()));
        wait("start", &|s| s.turn_count as usize > turn);
        wait("reply", &|s| !s.turn_active);
        let state = tab.state();
        assert!(state.error_banner.is_none(), "{:?}", state.error_banner);
        let reply: String = state.items[before..]
            .iter()
            .filter_map(|item| match item {
                StreamItem::Assistant { markdown, .. } => Some(markdown.as_str()),
                _ => None,
            })
            .collect();
        let said = state.companion_comment.as_ref().filter(|(_, at)| Some(*at) != last);
        eprintln!("[{agent}] {}\n   reply: {:?}\n   comment: {:?}", pet.map_or("-", |p| p.0), reply.trim(), said.map(|s| &s.0));
        assert!(!reply.trim().is_empty() && !reply.contains("pet-comment"));
        asked += usize::from(pet.is_some());
        answered += usize::from(said.is_some());
    }
    tab.send(Cmd::Shutdown);
    eprintln!("[{agent}] {answered} comments for {asked} requests");
    assert!(answered > 0);
}
