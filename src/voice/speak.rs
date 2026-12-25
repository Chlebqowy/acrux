//! Text to speech: Piper on Linux (`assets`), the system's own voices on Windows and macOS.
//! [`synthesize`] makes a WAV file's bytes, also for a linked phone; [`say`] plays them here. The
//! next sentence is made while the last one is heard.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel, sync_channel};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use super::{assets, audio};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Spoken {
    Started,
    /// Something to wait for, such as a voice being installed; empty: it is over.
    Notice(String),
    /// Everything queued was spoken, or [`hush`] stopped it.
    Done,
    Failed(String),
}

pub fn hide_window(command: &mut Command) {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command, 0x0800_0000);
    #[cfg(not(windows))]
    let _ = command;
}

/// Whether this system can speak at all (the voice may still have to be fetched).
pub fn supported() -> bool {
    cfg!(feature = "dictation") && cfg!(any(windows, target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))
}

/// Common words that tell the languages with a voice apart.
const WORDS: [(&str, &[&str]); 5] = [
    ("en", &["the", "and", "is", "to", "of", "in", "it", "you", "that", "for", "with", "this", "are", "not", "i", "was", "now"]),
    ("de", &["der", "die", "das", "und", "ist", "nicht", "ich", "ein", "eine", "zu", "mit", "auf", "für", "sie", "den", "es", "wird"]),
    ("es", &["el", "la", "los", "las", "y", "es", "que", "de", "en", "un", "una", "por", "con", "para", "se", "no", "está"]),
    ("fr", &["le", "la", "les", "et", "est", "que", "de", "un", "une", "des", "dans", "pour", "pas", "je", "vous", "sur", "avec"]),
    ("pl", &["i", "w", "na", "nie", "to", "jest", "się", "z", "że", "do", "jak", "dla", "są", "już", "tak", "teraz", "można"]),
];

/// The voice for `text`: that of its language where the words tell, else of the chosen one.
pub fn voice_for(text: &str, chosen: &str) -> &'static str {
    let score = |words: &[&str]| text.split(|c: char| !c.is_alphabetic()).filter(|w| words.contains(&w.to_lowercase().as_str())).count();
    let mut scores = WORDS.map(|(language, words)| (score(words), language));
    scores.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    if scores[0].0 >= 2 && scores[0].0 > scores[1].0 {
        return scores[0].1;
    }
    assets::voices().find(|v| *v == chosen).unwrap_or("en")
}

/// Piper stays loaded between sentences and leaves after a quiet minute.
struct Piper {
    voice: &'static str,
    child: Child,
    ask: ChildStdin,
    made: BufReader<ChildStdout>,
    used: Instant,
}

impl Drop for Piper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

static PIPER: Mutex<Option<Piper>> = Mutex::new(None);
const IDLE: Duration = Duration::from_secs(60);

fn piper(text: &str, voice: &'static str) -> Result<Vec<u8>, String> {
    let mut slot = PIPER.lock().unwrap_or_else(PoisonError::into_inner);
    if slot.as_ref().is_some_and(|p| p.voice != voice) {
        *slot = None;
    }
    if slot.is_none() {
        let (program, model) = assets::piper(voice).ok_or("The voice isn’t installed")?;
        let mut command = Command::new(program);
        command.arg("--model").arg(model).args(["--json-input", "--quiet"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = command.spawn().map_err(|e| format!("The voice didn’t start: {e}"))?;
        let (Some(ask), Some(made)) = (child.stdin.take(), child.stdout.take()) else { return Err("The voice didn’t start".into()) };
        *slot = Some(Piper { voice, child, ask, made: BufReader::new(made), used: Instant::now() });
        std::thread::spawn(|| {
            loop {
                std::thread::sleep(IDLE / 4);
                let mut slot = PIPER.lock().unwrap_or_else(PoisonError::into_inner);
                if slot.as_ref().is_none_or(|p| p.used.elapsed() > IDLE) {
                    *slot = None;
                    return;
                }
            }
        });
    }
    let Some(running) = slot.as_mut() else { return Err("The voice didn’t start".into()) };
    let file = tempfile::Builder::new().prefix("acrux-voice-").suffix(".wav").tempfile().map_err(|e| e.to_string())?;
    let line = serde_json::json!({ "text": text, "output_file": file.path() });
    // It answers with the file's name once it is written.
    let mut answer = String::new();
    let done = writeln!(running.ask, "{line}").and_then(|()| running.ask.flush()).and_then(|()| running.made.read_line(&mut answer));
    running.used = Instant::now();
    if !matches!(done, Ok(n) if n > 0) {
        *slot = None;
        return Err("The voice stopped working".into());
    }
    std::fs::read(file.path()).map_err(|e| e.to_string())
}

/// Speaks standard input into the file in `ACRUX_WAV`.
const WINDOWS: &str = "$ErrorActionPreference='Stop';Add-Type -AssemblyName System.Speech;\
$r=New-Object IO.StreamReader([Console]::OpenStandardInput(),[Text.Encoding]::UTF8);\
$s=New-Object System.Speech.Synthesis.SpeechSynthesizer;$s.SetOutputToWaveFile($env:ACRUX_WAV);$s.Speak($r.ReadToEnd());$s.Dispose()";

fn system(text: &str) -> Result<Vec<u8>, String> {
    let dir = tempfile::Builder::new().prefix("acrux-voice-").tempdir().map_err(|e| e.to_string())?;
    let wav = dir.path().join("speech.wav");
    let mut command = if cfg!(windows) {
        let mut c = Command::new("powershell.exe");
        c.args(["-NoProfile", "-NonInteractive", "-Command", WINDOWS]).env("ACRUX_WAV", &wav);
        c
    } else {
        let mut c = Command::new("say");
        c.args(["--file-format=WAVE", "--data-format=LEI16@22050", "-f", "-", "-o"]).arg(&wav);
        c
    };
    hide_window(&mut command);
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| format!("The system’s voice didn’t start: {e}"))?;
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(text.as_bytes());
    }
    if !child.wait().is_ok_and(|status| status.success()) {
        return Err("The system’s voice failed".into());
    }
    std::fs::read(&wav).map_err(|e| e.to_string())
}

/// `text` as a WAV file, by an installed voice. Blocks while it works.
pub fn synthesize(text: &str, voice: &'static str) -> Result<Vec<u8>, String> {
    if !(supported() && assets::Need::Speak(voice).installed()) {
        return Err("The voice isn’t installed".into());
    }
    let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    if cfg!(target_os = "linux") { piper(&text, voice) } else { system(&text) }
}

/// Raised by [`hush`]: what was queued before is dropped.
static EPOCH: AtomicU64 = AtomicU64::new(0);

type Report = Arc<dyn Fn(Spoken) + Send + Sync>;

struct Line {
    epoch: u64,
    text: String,
    report: Report,
}

fn queue() -> &'static (Sender<Line>, Arc<AtomicUsize>) {
    static QUEUE: OnceLock<(Sender<Line>, Arc<AtomicUsize>)> = OnceLock::new();
    QUEUE.get_or_init(|| {
        let waiting = Arc::new(AtomicUsize::new(0));
        let (send, lines) = channel::<Line>();
        let (made, play) = sync_channel::<(Line, Result<Vec<u8>, String>)>(1);
        std::thread::spawn(move || {
            for line in lines {
                let stale = || line.epoch != EPOCH.load(Ordering::SeqCst);
                let wav = if stale() {
                    Ok(Vec::new())
                } else {
                    let voice = voice_for(&line.text, &super::config().language);
                    assets::ensure(assets::Need::Speak(voice), &|text| (line.report)(Spoken::Notice(text)), &stale).and_then(|()| synthesize(&line.text, voice))
                };
                if made.send((line, wav)).is_err() {
                    return;
                }
            }
        });
        let left = waiting.clone();
        std::thread::spawn(move || {
            for (line, wav) in play {
                let stale = || line.epoch != EPOCH.load(Ordering::SeqCst);
                let played = if stale() {
                    Ok(())
                } else {
                    wav.and_then(|wav| audio::read_wav(&wav).ok_or_else(|| "The voice made no sound".to_owned())).and_then(|(samples, rate)| {
                        (line.report)(Spoken::Started);
                        audio::play(&samples, rate, stale)
                    })
                };
                let last = left.fetch_sub(1, Ordering::SeqCst) == 1;
                match played {
                    // `hush` reported the end already.
                    _ if stale() => {}
                    Err(why) => {
                        EPOCH.fetch_add(1, Ordering::SeqCst);
                        (line.report)(Spoken::Failed(why));
                    }
                    Ok(()) if last => (line.report)(Spoken::Done),
                    Ok(()) => {}
                }
            }
        });
        (send, waiting)
    })
}

/// Speaks `text` after what is already queued; `report` is called from another thread.
pub fn say(text: String, report: impl Fn(Spoken) + Send + Sync + 'static) {
    let (send, waiting) = queue();
    waiting.fetch_add(1, Ordering::SeqCst);
    let _ = send.send(Line { epoch: EPOCH.load(Ordering::SeqCst), text, report: Arc::new(report) });
}

/// Stops speaking and forgets what was queued.
pub fn hush() {
    EPOCH.fetch_add(1, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_voice_by_the_words() {
        assert_eq!(voice_for("The tests pass and the build is done.", "de"), "en");
        assert_eq!(voice_for("Testy przechodzą i to jest już gotowe, nie ma błędów.", ""), "pl");
        assert_eq!(voice_for("Der Test ist fertig und die Datei wird gespeichert.", "en"), "de");
        assert_eq!(voice_for("Fertig!", "de"), "de");
        assert_eq!(voice_for("Hotovo.", "cs"), "en");
    }

    /// `cargo test --release speaks_a -- --ignored --nocapture`, with the voice installed.
    #[test]
    #[ignore = "needs the voice"]
    fn speaks_a_sentence_into_a_wav_file() {
        for text in ["Hello there.", "It says \"quoted\" text\nand C:\\paths."] {
            let started = Instant::now();
            let (samples, rate) = audio::read_wav(&synthesize(text, "en").unwrap()).unwrap();
            println!("{:.1} s of sound in {:?}", samples.len() as f32 / rate as f32, started.elapsed());
            assert!(audio::rms(&samples) > 0.01 && samples.len() > rate as usize / 2);
        }
    }
}
