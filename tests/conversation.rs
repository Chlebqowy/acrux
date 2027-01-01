//! The conversation view, headless: formatted markdown replies over the whole section; and,
//! a two-turn Claude CLI exchange using a local fixture or a signed-in CLI.

#[path = "../src/test_profile.rs"]
mod test_profile;

use std::time::{Duration, Instant};

use acrux::orbit::backend::{BackendKind, ResumeMode};
use acrux::orbit::companion;
use acrux::orbit::config::AppConfig;
use acrux::orbit::core::{self, Cmd, TabSpec};
use acrux::orbit::state::StreamItem;
use acrux::prelude::*;
use acrux::ui::Shell;
use egui::{Pos2, RawInput, Rect, Shape, vec2};

/// Every text painted inside `area`, with its left edge.
fn texts(shape: &Shape, clip: Rect, area: Rect, out: &mut Vec<(String, f32)>) {
    match shape {
        Shape::Text(t) if area.contains(clip.center()) && area.contains(t.pos) => {
            out.push((t.galley.text().to_owned(), t.pos.x));
        }
        Shape::Vec(shapes) => shapes.iter().for_each(|s| texts(s, clip, area, out)),
        _ => {}
    }
}

#[test]
fn the_conversation_renders_markdown_over_the_whole_section() {
    let mut config = acrux::setup::config();
    config.app.log_errors = false;
    let mut app = acrux::setup::build_with(config, Shell::with_demo(Some("populated".to_owned())));
    let ctx = egui::Context::default();
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 3000.0));
    let mut painted = Vec::new();
    for i in 0..4 {
        let input = RawInput { screen_rect: Some(screen), time: Some(f64::from(i) * 0.5), ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| app.frame_ui(ui));
        output.textures_delta.clear();
        let body = app.layout().component(Name::new("body")).unwrap().inner;
        painted.clear();
        for clipped in &output.shapes {
            texts(&clipped.shape, clipped.clip_rect, body, &mut painted);
        }
    }
    assert!(app.shown_errors().is_empty());
    let body = app.layout().component(Name::new("body")).unwrap().inner;
    assert!(!painted.iter().any(|(t, _)| t == "You" || t.starts_with('◆')), "{painted:?}");
    // Conversation text starts at the section's left edge (its margin and the message's line), not
    // in a centred column.
    assert!(painted.iter().any(|(t, x)| t.starts_with("Replaced") && *x - body.left() < 40.0), "{painted:?}");
    // Assistant replies render formatted markdown (bullets, code block header + Copy, no raw syntax).
    assert!(painted.iter().any(|(t, _)| t.starts_with("• Sidebar & Inspector")), "{painted:?}");
    assert!(painted.iter().any(|(t, _)| t == "rust"), "{painted:?}");
    assert!(painted.iter().any(|(t, _)| t == "Copy"), "{painted:?}");
    assert!(!painted.iter().any(|(t, _)| t.contains("**Sidebar") || t.contains("```rust")), "{painted:?}");
    // Collapsible skills/tools and files modified pills render collapsed by default.
    assert!(painted.iter().any(|(t, _)| t == "2 tools used"), "{painted:?}");
    assert!(painted.iter().any(|(t, _)| t == "2 files (1 modified)"), "{painted:?}");
    assert!(painted.iter().any(|(t, _)| t == "+1"), "{painted:?}");
    assert!(painted.iter().any(|(t, _)| t == "-1"), "{painted:?}");
    assert!(!painted.iter().any(|(t, _)| t == "Changed only"), "{painted:?}");
    // Mobile agent message header: author name next to the 28 px avatar, body indented 25 px.
    let author_x = painted.iter().find(|(t, _)| t == "Claude Code").map(|(_, x)| *x).expect("agent author heading");
    assert!(author_x - body.left() >= 40.0, "author should sit to the right of the 28 px avatar: {author_x}");
}

#[test]
fn system_notes_turn_uses_system_author_header() {
    let mut config = acrux::setup::config();
    config.app.log_errors = false;
    let mut app = acrux::setup::build_with(config, Shell::with_demo(Some("error".to_owned())));
    let ctx = egui::Context::default();
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0));
    let mut painted = Vec::new();
    for i in 0..4 {
        let input = RawInput { screen_rect: Some(screen), time: Some(f64::from(i) * 0.25), ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| app.frame_ui(ui));
        output.textures_delta.clear();
        let body = app.layout().component(Name::new("body")).unwrap().inner;
        painted.clear();
        for clipped in &output.shapes {
            texts(&clipped.shape, clipped.clip_rect, body, &mut painted);
        }
    }
    assert!(app.shown_errors().is_empty());
    assert!(painted.iter().any(|(t, _)| t == "System"), "{painted:?}");
    assert!(!painted.iter().any(|(t, _)| t == "Claude Code"), "{painted:?}");
}

/// Every text painted inside `area`, with its centre point.
fn text_centers(shape: &Shape, clip: Rect, area: Rect, out: &mut Vec<(String, Pos2)>) {
    match shape {
        Shape::Text(t) if area.contains(clip.center()) && area.contains(t.pos) => {
            out.push((t.galley.text().to_owned(), t.pos + t.galley.size() * 0.5));
        }
        Shape::Vec(shapes) => shapes.iter().for_each(|s| text_centers(s, clip, area, out)),
        _ => {}
    }
}

fn click_events(pos: Pos2) -> Vec<egui::Event> {
    let button = egui::PointerButton::Primary;
    let modifiers = egui::Modifiers::NONE;
    vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton { pos, button, pressed: true, modifiers },
        egui::Event::PointerButton { pos, button, pressed: false, modifiers },
    ]
}

#[test]
fn files_and_tools_pills_expand_filter_and_collapse() {
    let mut config = acrux::setup::config();
    config.app.log_errors = false;
    let mut app = acrux::setup::build_with(config, Shell::with_demo(Some("populated".to_owned())));
    let ctx = egui::Context::default();
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 3000.0));
    let mut time = 0.0;
    let mut run = |events: Vec<egui::Event>| -> Vec<(String, Pos2)> {
        let mut out = Vec::new();
        for ev in [events, Vec::new(), Vec::new()] {
            time += 0.25;
            let input = RawInput { screen_rect: Some(screen), time: Some(time), events: ev, ..Default::default() };
            let mut full = ctx.run_ui(input, |ui| app.frame_ui(ui));
            full.textures_delta.clear();
            let body = app.layout().component(Name::new("body")).unwrap().inner;
            out.clear();
            for clipped in &full.shapes {
                text_centers(&clipped.shape, clipped.clip_rect, body, &mut out);
            }
        }
        assert!(app.shown_errors().is_empty());
        out
    };

    let items = run(Vec::new());
    let files_pos = items.iter().find(|(t, _)| t == "2 files (1 modified)").map(|(_, p)| *p).expect("files pill");
    assert!(!items.iter().any(|(t, _)| t == "client.rs"));
    assert!(!items.iter().any(|(t, _)| t == "mod.rs"));

    // The first expansion starts filtered to changed files.
    let items = run(click_events(files_pos));
    assert!(items.iter().any(|(t, _)| t == "Changed only"), "{items:?}");
    assert!(!items.iter().any(|(t, _)| t == "client.rs"), "{items:?}");
    assert!(items.iter().any(|(t, _)| t == "mod.rs"), "{items:?}");
    assert!(items.iter().any(|(t, _)| t == "Edited"), "{items:?}");
    assert!(items.iter().any(|(t, _)| t == "Edit"), "{items:?}");

    // Turning off Changed only also reveals read-only files.
    let filter_pos = items.iter().find(|(t, _)| t == "Changed only").map(|(_, p)| *p).expect("filter pill");
    let items = run(click_events(filter_pos));
    assert!(items.iter().any(|(t, _)| t == "client.rs"), "{items:?}");
    assert!(items.iter().any(|(t, _)| t == "Read"), "{items:?}");
    assert!(items.iter().any(|(t, _)| t == "mod.rs"), "{items:?}");

    // Click main files pill again: collapses completely.
    let files_pos = items.iter().find(|(t, _)| t == "2 files (1 modified)").map(|(_, p)| *p).expect("files pill");
    let items = run(click_events(files_pos));
    assert!(!items.iter().any(|(t, _)| t == "Changed only"), "{items:?}");
    assert!(!items.iter().any(|(t, _)| t == "mod.rs"), "{items:?}");

    // Click "2 tools used": expands to show the tool cards, then collapses again.
    let tools_pos = items.iter().find(|(t, _)| t == "2 tools used").map(|(_, p)| *p).expect("tools pill");
    let items = run(click_events(tools_pos));
    assert!(items.iter().any(|(t, _)| t.contains("read_file")), "{items:?}");
    assert!(items.iter().any(|(t, _)| t.contains("edit_file")), "{items:?}");
    let tools_pos = items.iter().find(|(t, _)| t == "2 tools used").map(|(_, p)| *p).expect("tools pill");
    let items = run(click_events(tools_pos));
    assert!(!items.iter().any(|(t, _)| t.contains("read_file")), "{items:?}");
}

#[test]
fn conversation_mode_enter_expands_and_toggles_parts() {
    let mut config = acrux::setup::config();
    config.app.log_errors = false;
    let shell = Shell::with_demo(Some("populated".to_owned()));
    let mut app = acrux::setup::build_with(config, shell.clone());
    let ctx = egui::Context::default();
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0));
    let mut time = 0.0;
    // Wait for the demo tab's background task to publish the populated conversation.
    for _ in 0..40 {
        time += 0.25;
        let input = RawInput { screen_rect: Some(screen), time: Some(time), ..Default::default() };
        ctx.run_ui(input, |ui| app.frame_ui(ui)).textures_delta.clear();
        if shell.with(&ctx, |a| a.active_state().is_some_and(|s| !s.items.is_empty())) {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    shell.with(&ctx, |a| a.focus_composer = true);
    for _ in 0..3 {
        time += 0.25;
        let input = RawInput { screen_rect: Some(screen), time: Some(time), ..Default::default() };
        ctx.run_ui(input, |ui| app.frame_ui(ui)).textures_delta.clear();
    }
    let mut press_mods = |key: egui::Key, modifiers: egui::Modifiers| {
        let ev = egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        for events in [vec![ev], Vec::new(), Vec::new()] {
            time += 0.25;
            let input = RawInput { screen_rect: Some(screen), time: Some(time), events, ..Default::default() };
            ctx.run_ui(input, |ui| app.frame_ui(ui)).textures_delta.clear();
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(app.shown_errors().is_empty());
    };
    let ctrl_shift = egui::Modifiers { ctrl: true, command: true, shift: true, ..egui::Modifiers::NONE };
    let acrux = |f: &dyn Fn(&mut acrux::ui::Acrux)| shell.with(&ctx, f);
    let mode = || shell.with(&ctx, |a| a.mode);

    // Enter conversation mode (Ctrl+Shift+M).
    press_mods(egui::Key::M, ctrl_shift);
    assert_eq!(mode(), acrux::ui::mode::Mode::Conversation);

    // Start on the latest part (a reply): Enter folds, Enter again unfolds, staying in Conversation mode.
    let last_item = shell.with(&ctx, |a| {
        let s = a.active_state().unwrap();
        let list = acrux::ui::conversation::parts(&s);
        list[a.reading.at(list.len()).unwrap()].item
    });
    assert!(shell.with(&ctx, |a| !a.reading.folded.contains(&last_item)));
    press_mods(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(mode(), acrux::ui::mode::Mode::Conversation);
    assert!(shell.with(&ctx, |a| a.reading.folded.contains(&last_item)));
    press_mods(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(mode(), acrux::ui::mode::Mode::Conversation);
    assert!(shell.with(&ctx, |a| !a.reading.folded.contains(&last_item)));

    // Jump to a tool call: Enter expands it, Enter again collapses it.
    press_mods(egui::Key::OpenBracket, egui::Modifiers::NONE);
    let tool_idx = shell.with(&ctx, |a| {
        let s = a.active_state().unwrap();
        let list = acrux::ui::conversation::parts(&s);
        match list[a.reading.at(list.len()).unwrap()].kind {
            acrux::ui::conversation::Kind::Tool(i) => i,
            other => panic!("expected tool part, got {other:?}"),
        }
    });
    let was_expanded = shell.with(&ctx, |a| a.active_state().unwrap().tools[tool_idx].expanded);
    press_mods(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(mode(), acrux::ui::mode::Mode::Conversation);
    assert_eq!(shell.with(&ctx, |a| a.active_state().unwrap().tools[tool_idx].expanded), !was_expanded);
    press_mods(egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(mode(), acrux::ui::mode::Mode::Conversation);
    assert_eq!(shell.with(&ctx, |a| a.active_state().unwrap().tools[tool_idx].expanded), was_expanded);

    // Jump to a thought part (if present in demo) and verify Enter expands and collapses it too.
    let thought_pos = shell.with(&ctx, |a| {
        let s = a.active_state().unwrap();
        acrux::ui::conversation::parts(&s)
            .iter()
            .enumerate()
            .find_map(|(idx, p)| (p.kind == acrux::ui::conversation::Kind::Thought).then_some((idx, p.item)))
    });
    if let Some((idx, item)) = thought_pos {
        acrux(&|a| a.reading.cursor = Some(idx));
        let expanded = || {
            shell.with(&ctx, |a| {
                matches!(a.active_state().unwrap().items[item], StreamItem::Assistant { thought_expanded: true, .. })
            })
        };
        assert!(!expanded());
        press_mods(egui::Key::Enter, egui::Modifiers::NONE);
        assert_eq!(mode(), acrux::ui::mode::Mode::Conversation);
        assert!(expanded());
        press_mods(egui::Key::Enter, egui::Modifiers::NONE);
        assert_eq!(mode(), acrux::ui::mode::Mode::Conversation);
        assert!(!expanded());
    }

    // Esc still leaves conversation mode back to the composer.
    press_mods(egui::Key::Escape, egui::Modifiers::NONE);
    assert_eq!(mode(), acrux::ui::mode::Mode::Composer);
}

fn collect_text_rects(shape: &Shape, clip: Rect, out: &mut Vec<(String, Rect)>) {
    match shape {
        Shape::Text(t) => {
            let visible = t.visual_bounding_rect().intersect(clip);
            if visible.is_positive() {
                out.push((t.galley.text().to_owned(), visible));
            }
        }
        Shape::Vec(shapes) => shapes.iter().for_each(|s| collect_text_rects(s, clip, out)),
        _ => {}
    }
}

#[test]
fn conversation_stays_clear_of_mode_guide_on_narrow_and_wide_windows() {
    let sizes = [
        vec2(720.0, 480.0),
        vec2(720.0, 600.0),
        vec2(800.0, 600.0),
        vec2(850.0, 650.0),
        vec2(1000.0, 700.0),
        vec2(1150.0, 750.0),
        vec2(1440.0, 900.0),
    ];
    let stream_snippets = [
        "Replaced the 4-sided",
        "Sidebar & Inspector",
        "Center stream",
        "Contrast checks",
        "let divider",
        "1 sub-agent",
        "2 files",
        // The plan card is all that fits in the smallest window.
        "Inspect ACP stdio handshake",
        "Collapse touching pane dividers",
    ];
    let ctrl_shift = egui::Modifiers { ctrl: true, command: true, shift: true, ..egui::Modifiers::NONE };
    let mut config = acrux::setup::config();
    config.app.log_errors = false;
    let shell = Shell::with_demo(Some("populated".to_owned()));
    let mut app = acrux::setup::build_with(config, shell.clone());
    let ctx = egui::Context::default();
    let mut time = 0.0;

    for size in sizes {
        let screen = Rect::from_min_size(Pos2::ZERO, size);
        for conv_mode in [false, true] {
            let mut last_shapes = Vec::new();
            let mut step = |events: Vec<egui::Event>| {
                time += 0.25;
                let input = RawInput { screen_rect: Some(screen), time: Some(time), events, ..Default::default() };
                let mut output = ctx.run_ui(input, |ui| app.frame_ui(ui));
                output.textures_delta.clear();
                last_shapes = output.shapes;
                assert!(app.shown_errors().is_empty());
            };
            let want = if conv_mode {
                acrux::ui::mode::Mode::Conversation
            } else {
                acrux::ui::mode::Mode::Composer
            };
            if shell.with(&ctx, |a| a.mode) != want {
                let key = if conv_mode { egui::Key::M } else { egui::Key::Space };
                step(vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: ctrl_shift,
                }]);
            }
            for _ in 0..4 {
                step(Vec::new());
            }
            assert_eq!(shell.with(&ctx, |a| a.mode), want);

            let tabs = app.layout().component(Name::new("tabs")).unwrap().inner;
            let cards = acrux::ui::mode::guide_cards(&ctx);
            assert!(!cards.is_empty(), "expected mode guide at {size:?} conv_mode={conv_mode}");
            if conv_mode {
                assert_eq!(cards.len(), 2, "expected both guide cards in Conversation mode at {size:?}");
            }
            for card in &cards {
                assert!(
                    card.left() >= tabs.left() - 1.0 && card.right() <= tabs.right() + 1.0,
                    "guide card {card:?} escaped tab strip {tabs:?} at {size:?} conv_mode={conv_mode}"
                );
            }

            let mut painted = Vec::new();
            for clipped in &last_shapes {
                collect_text_rects(&clipped.shape, clipped.clip_rect, &mut painted);
            }
            let stream_texts: Vec<_> = painted
                .into_iter()
                .filter(|(text, _)| stream_snippets.iter().any(|needle| text.contains(needle)))
                .collect();
            assert!(
                !stream_texts.is_empty(),
                "expected visible conversation content at {size:?} conv_mode={conv_mode}"
            );
            for (text, rect) in &stream_texts {
                for card in &cards {
                    let overlap = rect.intersect(*card);
                    assert!(
                        !overlap.is_positive() || overlap.width() <= 1.0 || overlap.height() <= 1.0,
                        "conversation text {text:?} at {rect:?} overlaps guide card {card:?} (overlap {overlap:?}) at {size:?} conv_mode={conv_mode}"
                    );
                }
            }
        }
    }
}

/// Set ACRUX_LIVE_CLAUDE=1 to run the same assertions against a signed-in CLI.
/// That mode uses a little account quota.
#[test]
fn a_prompt_gets_a_reply_from_claude() {
    let live = std::env::var("ACRUX_LIVE_CLAUDE").as_deref() == Ok("1");
    if !live && test_profile::isolated(|cmd, home| {
        let cli = home.join(format!("claude{}", std::env::consts::EXE_SUFFIX));
        let status = std::process::Command::new("rustc")
            .args(["--edition=2024", "tests/fixtures/claude.rs", "-o"])
            .arg(&cli)
            .status().unwrap();
        assert!(status.success());
        let memory = home.join(format!("agent-memory{}", std::env::consts::EXE_SUFFIX));
        std::fs::copy(&cli, &memory).unwrap();
        cmd.env("ACRUX_MEMORY_BIN", memory);
        cmd.env("PATH", home).env_remove("ANTHROPIC_API_KEY").env("TEMP", home).env("TMP", home);
    }) {
        return;
    }
    if !live {
        let root = std::path::PathBuf::from(std::env::var_os("ACRUX_TEST_HOME").unwrap());
        assert!(acrux::state_dir().unwrap().starts_with(&root));
        assert!(acrux::config_dir().unwrap().starts_with(&root));
    }
    let rt = tokio::runtime::Runtime::new().unwrap();
    let config = AppConfig { auto_sync_cloud: false, auto_sync_agent_setup: false, ..AppConfig::default() };
    let globals = core::demo_globals(&config, std::sync::Arc::new(|| {}));
    let cwd = std::env::temp_dir().to_string_lossy().to_string();
    let spec = TabSpec { backend: BackendKind::Claude, cwd, resume: ResumeMode::Fresh, demo: None };
    let tab = core::spawn_tab(rt.handle(), spec, config, globals);
    let wait = |what: &str, done: &dyn Fn(&acrux::orbit::state::AppState) -> bool| {
        let start = Instant::now();
        while !done(&tab.state()) {
            if start.elapsed() > Duration::from_secs(if live { 60 } else { 10 }) {
                let s = tab.state();
                panic!("{what}: {:?}, {} items, {} protocol events", s.error_banner, s.items.len(), s.acp_log.len());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    wait("session", &|s| s.session_id.is_some());
    for (turn, word) in ["pineapple", "again"].into_iter().enumerate() {
        let prompt = if turn == 0 {
            format!("Reply with only the word {word}.")
        } else {
            "Which word did you just reply with? Reply with only that word.".to_owned()
        };
        let before = tab.state().items.len();
        if turn == 1 {
            companion::offer(companion::build_instruction("Pip", "playful.", ""));
        }
        tab.send(Cmd::Submit(prompt.clone()));
        wait("turn start", &|s| s.turn_count as usize > turn);
        wait("reply", &|s| !s.turn_active);
        let state = tab.state();
        let new = &state.items[before..];
        let start = new.iter().position(|item| matches!(item, StreamItem::User { text, .. } if text == &prompt))
            .expect("submitted prompt in transcript");
        let reply = new[start + 1..].iter().rev().find_map(|i| match i {
            StreamItem::Assistant { markdown, .. } => Some(markdown.to_lowercase()),
            _ => None,
        });
        println!("turn {turn}: {reply:?} (error: {:?})", state.error_banner);
        assert!(state.error_banner.is_none(), "{:?}", state.error_banner);
        assert_eq!(reply.as_deref().map(str::trim), Some("pineapple"));
        // Its comment reaches the companion and never the conversation; the request is used up.
        assert!(!companion::is_waiting());
        let comment = state.companion_comment.as_ref().map(|(text, _)| text.as_str());
        if !live {
            assert_eq!(comment, (turn == 1).then_some("Fruity!"));
        }
        // The transcript's counts replace the estimates shortly after the turn.
        wait("usage", &|s| s.usage_exact && s.turn_count as usize == turn + 1);
        let state = tab.state();
        println!("{:?} (reported cost: {})", acrux::orbit::session_usage::describe(&state), state.cost_reported);
        assert!(state.used_tokens > 1000 && state.context_window() >= 200_000 && state.cost_reported);
    }
    if !live {
        let waiting = std::env::temp_dir().join(".claude/projects/test/waiting");
        tab.send(Cmd::Submit("hold this reply".into()));
        wait("stalled turn", &|s| s.turn_active && waiting.exists());
        tab.send(Cmd::Halt);
        wait("stop", &|s| !s.turn_active);
        let before = tab.state().items.len();
        tab.send(Cmd::Submit("retry after stop".into()));
        wait("retry", &|s| !s.turn_active && s.items.iter().skip(before).any(|i| {
            matches!(i, StreamItem::Assistant { markdown, .. } if !markdown.is_empty())
        }));
        let state = tab.state();
        let replies: Vec<_> = state.items.iter().skip(before).filter_map(|i| match i {
            StreamItem::Assistant { markdown, .. } => Some(markdown.trim()),
            _ => None,
        }).collect();
        assert_eq!(replies, ["fresh"]);
        drop(state);
        let root = std::env::temp_dir();
        wait("memory after retry", &|_| root.join("learned-retry").exists());
        assert!(root.join("learned-first").exists());
        assert!(!root.join("learned-cancelled").exists());
    }
    tab.send(Cmd::Shutdown);
}
