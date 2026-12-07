//! The demo's linked computer: canned answers to [`super::link::PeerLink`]'s messages, so demo
//! and screenshot runs never touch a network or a disk.

use serde_json::{Value, json};

const MAIN: &str = "//! Reads the rain gauge and keeps a day of samples.\n\nuse std::time::Duration;\n\nconst MM_PER_TIP: f32 = 0.2794;\n\nfn main() {\n    let every = Duration::from_secs(60);\n    println!(\"sampling every {every:?}, {MM_PER_TIP} mm per tip\");\n}\n";

pub(super) fn answer(message: &Value) -> Result<Value, String> {
    let kind = message["type"].as_str().unwrap_or_default();
    let path = message["path"].as_str().filter(|p| !p.is_empty()).unwrap_or("/home/sam/projects/weather-station");
    Ok(match kind {
        "fs:list_dirs" => {
            let at = path.trim_end_matches('/');
            let item = |name: &str| json!({ "name": name, "path": format!("{at}/{name}") });
            let parent = at.rsplit_once('/').map(|(parent, _)| if parent.is_empty() { "/" } else { parent });
            let dirs = ["calibration", "firmware", "src"].map(item);
            let files = ["Cargo.toml", "README.md", "main.rs"].map(item);
            json!({ "type": "fs:dirs", "cwd": at, "parent": parent, "home": "/home/sam", "dirs": dirs, "files": files })
        }
        "file:read" => json!({ "type": "file:content", "path": path, "content": MAIN }),
        "file:read_bytes" => {
            use base64::Engine as _;
            let content = base64::engine::general_purpose::STANDARD.encode(MAIN);
            json!({ "type": "file:content", "path": path, "contentBase64": content })
        }
        "cmd:exec" => json!({ "type": "cmd:result", "result": { "stdout": "studio-linux\n", "exitCode": 0, "durationMs": 12 } }),
        _ => return Err("Nothing changes in the demo".to_owned()),
    })
}
