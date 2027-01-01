use acrux_core::*;
#[test]
fn game_and_rediscovery() {
    let id = format!("codex:test-{}", std::process::id());
    let root = std::env::temp_dir().join(format!("chat-test-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    // This integration test runs alone in its own process.
    unsafe { std::env::set_var("ACRUX_CHAT_DIR", &root) };
    register(&id, "game.chess", "Chess").unwrap();
    register(&id, "tui", "Native").unwrap();
    assert!(visible(&id, "game.chess"));
    assert!(!visible(&id, "naron"));
    let mut c = read(&id).unwrap().unwrap();
    c.rule = Rule::Blacklist(vec!["acrux".into()]);
    c.save(true).unwrap();
    assert!(!visible(&id, "acrux"));
    assert!(visible(&id, "naron"));
    std::fs::remove_dir_all(root).unwrap();
}
