//! A local two-turn stream-json peer. Use the same CLI pipes and transcript
//! discovery as a live session, with no account, model, or network dependency.
use std::io::{BufRead, Write};

fn main() {
    if std::env::current_exe().unwrap().file_stem().unwrap() == "agent-memory" {
        let request = std::io::read_to_string(std::io::stdin()).unwrap();
        if request.contains(r#""op":"recall""#) {
            println!(r#"["remembered sample"]"#);
        } else if request.contains(r#""op":"learn""#) {
            assert!(!request.contains("remembered sample"));
            let marker = if request.contains("retry after stop") {
                "learned-retry"
            } else if request.contains("hold this reply") {
                "learned-cancelled"
            } else if request.contains("pineapple") {
                "learned-first"
            } else {
                "learned-other"
            };
            std::fs::write(std::env::temp_dir().join(marker), "").unwrap();
            println!("[]");
        }
        return;
    }
    if !std::env::args().any(|arg| arg == "-p") {
        println!("Claude Code fixture --append-system-prompt");
        return;
    }
    let project = std::env::current_dir().unwrap().join(".claude/projects/test");
    std::fs::create_dir_all(&project).unwrap();
    let mut log = std::fs::OpenOptions::new().create(true).append(true)
        .open(project.join("acrux-fixture.jsonl")).unwrap();
    let mut turns = 0;
    let mut stalled = false;
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        if line.contains("acrux-models") {
            println!(r#"{{"type":"control_response","response":{{"subtype":"success","request_id":"acrux-models","response":{{"models":[]}}}}}}"#);
            continue;
        }
        if !line.contains(r#""type":"user""#) {
            continue;
        }
        if line.contains("hold this reply") {
            stalled = true;
            std::fs::write(project.join("waiting"), "").unwrap();
            continue;
        }
        if line.contains("retry after stop") {
            // An unretired worker ignores interrupt and emits the delayed turn first.
            if stalled {
                println!(r#"{{"type":"assistant","message":{{"id":"late","content":[{{"type":"text","text":"late"}}]}}}}"#);
                println!(r#"{{"type":"result","subtype":"success"}}"#);
            } else {
                assert!(std::env::args().any(|arg| arg == "acrux-fixture"));
            }
            println!(r#"{{"type":"assistant","message":{{"id":"retry","content":[{{"type":"text","text":"fresh"}}]}}}}"#);
            println!(r#"{{"type":"result","subtype":"success"}}"#);
            continue;
        }
        assert!(line.contains("remembered sample"));
        turns += 1;
        match turns {
            1 => assert!(line.contains("Reply with only the word pineapple.")),
            // The companion asked for a comment with this one.
            2 => assert!(line.contains("Which word did you just reply with?") && line.contains("<pet-comment>")),
            _ => panic!("unexpected extra turn"),
        }
        println!(r#"{{"type":"system","subtype":"init","session_id":"acrux-fixture","model":"claude-opus-5-5"}}"#);
        let comment = if turns == 2 { r"\n\n<pet-comment>Fruity!</pet-comment>" } else { "" };
        let assistant = format!(r#"{{"type":"assistant","session_id":"acrux-fixture","message":{{"id":"m{turns}","model":"claude-opus-5-5","content":[{{"type":"text","text":"pineapple{comment}"}}],"usage":{{"input_tokens":1200,"output_tokens":3}}}}}}"#);
        writeln!(log, "{line}\n{assistant}").unwrap();
        println!("{assistant}");
        println!(r#"{{"type":"result","subtype":"success","total_cost_usd":0.0{turns},"modelUsage":{{"claude-opus-5-5":{{"contextWindow":200000}}}}}}"#);
    }
}
