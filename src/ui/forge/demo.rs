//! Canned issues and requests for screenshots.

use super::api::*;
use super::state::{FileView, Forge, Lines, List, Open, Question, Review, Run};

fn item(number: u64, title: &str, author: &str, state: State, labels: &[&str], comments: u64, updated: &str) -> Item {
    Item {
        number,
        title: title.into(),
        author: author.into(),
        state,
        labels: labels.iter().map(|l| (*l).to_owned()).collect(),
        comments,
        created: "2026-12-01T09:00:00Z".into(),
        updated: updated.into(),
        url: format!("https://github.com/example/naron/issues/{number}"),
        ..Default::default()
    }
}

const OLD: &str = "use crate::audio::Frame;\n\n/// How loud a frame is, from 0 to 1.\nfn level(frame: &Frame) -> f32 {\n    let sum: f32 = frame.samples.iter().map(|s| s * s).sum();\n    (sum / frame.samples.len() as f32).sqrt() * 0.5\n}\n\nfn bars(level: f32, count: usize) -> Vec<f32> {\n    (0..count).map(|i| level * (i as f32 * 0.7).sin().abs()).collect()\n}\n";
const NEW: &str = "use crate::audio::Frame;\n\n/// How loud a frame is, from 0 to 1.\nfn level(frame: &Frame, peak: f32) -> f32 {\n    let sum: f32 = frame.samples.iter().map(|s| s * s).sum();\n    let loud = (sum / frame.samples.len() as f32).sqrt();\n    loud / peak\n}\n\nfn bars(level: f32, count: usize) -> Vec<f32> {\n    (0..count).map(|i| level * (i as f32 * 0.7).sin().abs()).collect()\n}\n";

impl Forge {
    /// A repository without open issues or requests.
    pub fn load_empty_demo(&mut self) {
        self.load_demo(false);
        for list in &mut self.lists {
            list.items.clear();
            list.filter = Filter::Open;
        }
    }

    /// Fills everything in; `open` shows an issue or a request instead of the lists.
    pub fn load_demo(&mut self, open: bool) {
        self.demo = true;
        self.supported = true;
        self.repo = Some(Repo {
            root: "/home/user/projects/naron".into(),
            host: "github.com".into(),
            slug: "example/naron".into(),
            remotes: vec!["github.com/upstream/naron".into()],
            signed_in: true,
            cli_installed: true,
            ..Default::default()
        });
        self.recent = vec!["example/acrux".into(), "gitlab.com/group/tools".into()];
        let mut issue = item(128, "Voice wave stops after switching to another tab", "robin", State::Open, &["bug", "voice"], 2, "2026-12-26T10:00:00Z");
        issue.body = "Start dictating, open **Files** and come back: the wave stays flat, but the text still arrives.\n\n1. `/dictate`\n2. Switch to Files\n3. Switch back\n\nSeen on Android 16 with Naron 3.3.2.".into();
        let mut pull = item(131, "Follow the microphone level without a delay", "robin", State::Open, &["voice"], 1, "2026-12-26T18:00:00Z");
        pull.body = "Reads the level on every frame instead of every 100 ms.\n\nFixes #128.".into();
        (pull.head, pull.base, pull.head_sha) = ("robin:wave-timing".into(), "main".into(), "4f2a9c1".into());
        let list = |items: Vec<Item>| List { items, loaded: true, filter: Filter::All, ..Default::default() };
        self.lists = [
            list(vec![
                issue.clone(),
                item(125, "Let the drawer remember its scroll position", "kim", State::Open, &["enhancement"], 5, "2026-12-24T10:00:00Z"),
                item(119, "Crash when a file name holds a line break", "noor", State::Open, &["bug", "files"], 3, "2026-12-20T10:00:00Z"),
                item(98, "Document the Termux permissions", "sam", State::Closed, &["docs"], 0, "2026-11-30T10:00:00Z"),
            ]),
            list(vec![
                pull.clone(),
                item(130, "Draft: split the settings file", "sam", State::Draft, &[], 0, "2026-12-25T10:00:00Z"),
                item(117, "Show the branch in the workspace bar", "kim", State::Merged, &["ui"], 8, "2026-12-18T10:00:00Z"),
            ]),
        ];
        if !open {
            return;
        }
        let Some(repo) = self.repo.clone() else { return };
        let comment = |author: &str, body: &str, note, path: &str, line| Comment { author: author.into(), body: body.into(), created: "2026-12-26T12:00:00Z".into(), note, path: path.into(), line };
        let issue_key = repo.key(Kind::Issue, 128);
        self.open[0] = Some(Open {
            key: issue_key.clone(),
            kind: Kind::Issue,
            item: issue,
            full: true,
            comments: vec![comment("kim", "Same here. It comes back when the microphone is restarted.", "", "", 0)],
            ..Default::default()
        });
        self.runs.insert(
            issue_key,
            Run {
                text: "**Summary**: the wave keeps the level of the frame in which the tab was left.\n\n**Likely cause**: `voice/panel.rs:84` only reads the level while the panel is drawn. Fairly sure.\n\n**Fix**: read the level in `voice_tick`, which runs on every tab. Small change, low risk.".into(),
                agent: "Claude".into(),
                ..Default::default()
            },
        );
        let file = |status, path: &str, additions, deletions| FileDiff { status, path: path.into(), additions, deletions, patch: "@@ -1,3 +1,4 @@\n a\n-b\n+c\n+d\n e".into(), ..Default::default() };
        self.open[1] = Some(Open {
            key: repo.key(Kind::Pull, 131),
            kind: Kind::Pull,
            item: pull,
            full: true,
            files: Some(vec![file("M", "src/voice/wave.rs", 3, 2), file("A", "src/voice/level.rs", 61, 0), file("M", "src/voice/panel.rs", 3, 12)]),
            comments: vec![comment("kim", "Does this hold for stereo input?", "", "src/voice/wave.rs", 5)],
            review: Some(Review {
                text: "Reads the microphone level on every frame, so the wave no longer lags. Close to ready: one division can fail on silence.".into(),
                listed: true,
                findings: vec![
                    Finding { path: "src/voice/wave.rs".into(), line: 7, severity: Severity::High, title: "Division by zero on silence".into(), body: "`peak` is 0 when nothing was recorded yet, so the level becomes NaN and the wave disappears.".into(), suggestion: "    loud / peak.max(f32::EPSILON)".into() },
                    Finding { path: "src/voice/panel.rs".into(), line: 2, severity: Severity::Low, title: "The gain is applied twice".into(), body: "`wave.rs` already scales the level.".into(), suggestion: String::new() },
                ],
            }),
            views: [("src/voice/wave.rs".to_owned(), FileView { open: true, old: Some(OLD.into()), new: Some(NEW.into()), ..Default::default() })].into(),
            questions: vec![Question {
                at: Lines { path: "src/voice/wave.rs".into(), from: 6, to: 6 },
                question: "Why is the factor 0.5 gone?".into(),
                answer: "The old code halved the level to keep loud speech below 1. Dividing by `peak` does that now, so the factor would only make the wave too small.".into(),
                ..Default::default()
            }],
            asking: Some(Lines { path: "src/voice/wave.rs".into(), from: 10, to: 11 }),
            skipped: [1].into(),
            ..Default::default()
        });
    }
}
