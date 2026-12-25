//! Speech for a linked phone: its microphone's sound comes here to be recognised (`speech:start`,
//! `speech:audio`, `speech:stop` → `speech:heard`) and its sentences come back as sound
//! (`speech:say` → `speech:said`). The phone's part is `android-egui/src/voice/linked.rs`. The
//! model and voices are this computer's (`crate::voice`), installed when first needed.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use crate::voice::{assets, audio, hear, speak};

/// For `bridge:hello`.
pub fn features() -> impl Iterator<Item = &'static str> {
    [("hear", hear::supported()), ("speak", speak::supported())].into_iter().filter_map(|(name, on)| on.then_some(name))
}

type Send = Arc<dyn Fn(Value) + std::marker::Send + Sync>;

/// A phone sends a moment at a time, and keeps at most half a minute while it is held up.
const MAX_SOUND: usize = 1_500_000;
/// A sentence; whole texts are the phone's to split.
const MAX_TEXT: usize = 4_000;

#[cfg(all(feature = "dictation", not(target_os = "android")))]
type Session = Arc<std::sync::Mutex<Option<hear::Session>>>;

/// What one connection is hearing. Dropping it ends that.
pub struct Speech {
    send: Send,
    #[cfg(all(feature = "dictation", not(target_os = "android")))]
    hearing: Option<(u64, Session, Arc<AtomicBool>)>,
    say: std::sync::mpsc::Sender<(Value, String, String)>,
    gone: Arc<AtomicBool>,
}

impl Drop for Speech {
    fn drop(&mut self) {
        self.gone.store(true, Ordering::Relaxed);
        self.end();
    }
}

impl Speech {
    pub fn new(send: impl Fn(Value) + std::marker::Send + Sync + 'static) -> Self {
        let send: Send = Arc::new(send);
        let gone = Arc::new(AtomicBool::new(false));
        let (say, lines) = std::sync::mpsc::channel::<(Value, String, String)>();
        let (out, left) = (send.clone(), gone.clone());
        // Sentence by sentence, in order; it waits without work until the first one.
        std::thread::spawn(move || {
            for (id, text, language) in lines {
                if left.load(Ordering::Relaxed) {
                    return;
                }
                out(match say_one(&text, &language) {
                    Ok((rate, pcm)) => json!({ "type": "speech:said", "id": id, "rate": rate, "data": STANDARD.encode(&pcm) }),
                    Err(error) => json!({ "type": "speech:said", "id": id, "error": error }),
                });
            }
        });
        Self {
            send,
            #[cfg(all(feature = "dictation", not(target_os = "android")))]
            hearing: None,
            say,
            gone,
        }
    }

    /// Whether `msg` was about speech.
    pub fn handle(&mut self, msg: &Value) -> bool {
        let text = |key: &str| msg[key].as_str().unwrap_or_default();
        match text("type") {
            "speech:start" => self.start(msg["id"].as_u64().unwrap_or_default(), text("language")),
            "speech:audio" => self.audio(msg["id"].as_u64().unwrap_or_default(), text("data")),
            "speech:stop" => self.stop(msg["id"].as_u64().unwrap_or_default(), msg["keep"].as_bool().unwrap_or_default()),
            "speech:say" => {
                let line: String = text("text").chars().take(MAX_TEXT).collect();
                let _ = self.say.send((msg["id"].clone(), line, text("language").to_owned()));
            }
            _ => return false,
        }
        true
    }

    #[cfg(not(all(feature = "dictation", not(target_os = "android"))))]
    fn start(&mut self, id: u64, _language: &str) {
        (self.send)(json!({ "type": "speech:heard", "id": id, "state": "failed", "text": "This build of Acrux has no dictation" }));
    }

    #[cfg(not(all(feature = "dictation", not(target_os = "android"))))]
    fn audio(&mut self, _id: u64, _data: &str) {}

    #[cfg(not(all(feature = "dictation", not(target_os = "android"))))]
    fn stop(&mut self, _id: u64, _keep: bool) {}

    #[cfg(not(all(feature = "dictation", not(target_os = "android"))))]
    fn end(&mut self) {}

    #[cfg(all(feature = "dictation", not(target_os = "android")))]
    fn start(&mut self, id: u64, language: &str) {
        self.end();
        let (session, dropped) = (Session::default(), Arc::new(AtomicBool::new(false)));
        self.hearing = Some((id, session.clone(), dropped.clone()));
        let send = self.send.clone();
        let tell = move |state: &str, text: String| send(json!({ "type": "speech:heard", "id": id, "state": state, "text": text }));
        let language = primary(language).to_owned();
        // The first answer comes at once, also while the model is being installed.
        std::thread::spawn(move || {
            tell("notice", String::new());
            let cancelled = || dropped.load(Ordering::Relaxed);
            let need = assets::Need::Hear(crate::voice::config().model);
            let made = assets::ensure(need, &|text| tell("notice", text), &cancelled).and_then(|()| {
                let tell = tell.clone();
                hear::Session::start(&language, move |heard| match heard {
                    hear::Heard::Partial(text) => tell("partial", text),
                    hear::Heard::Final(text) => tell("final", text),
                    hear::Heard::Failed(why) => tell("failed", why),
                    hear::Heard::Ready | hear::Heard::Notice(_) | hear::Heard::Level(_) => {}
                })
            });
            if cancelled() {
                return;
            }
            match made {
                Ok(made) => {
                    let mut slot = session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    *slot = Some(made);
                    drop(slot);
                    // Ended in between: nobody else would close it.
                    if cancelled() {
                        session.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                    } else {
                        tell("ready", String::new());
                    }
                }
                Err(why) => tell("failed", why),
            }
        });
    }

    #[cfg(all(feature = "dictation", not(target_os = "android")))]
    fn audio(&mut self, id: u64, data: &str) {
        let Some((_, session, _)) = self.hearing.as_ref().filter(|h| h.0 == id && data.len() <= MAX_SOUND) else { return };
        if let Some(session) = &*session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            && let Ok(pcm) = STANDARD.decode(data)
        {
            session.push(audio::from_pcm16(&pcm));
        }
    }

    #[cfg(all(feature = "dictation", not(target_os = "android")))]
    fn stop(&mut self, id: u64, keep: bool) {
        if self.hearing.as_ref().is_none_or(|h| h.0 != id) {
            return;
        }
        if keep && let Some((_, session, _)) = &self.hearing {
            // Taken out, so what it holds goes once the last words are out.
            if let Some(session) = session.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take() {
                session.finish();
            }
        }
        self.end();
    }

    #[cfg(all(feature = "dictation", not(target_os = "android")))]
    fn end(&mut self) {
        if let Some((_, session, dropped)) = self.hearing.take() {
            dropped.store(true, Ordering::Relaxed);
            session.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        }
    }
}

/// "en" of "en-GB".
fn primary(tag: &str) -> &str {
    tag.split('-').next().unwrap_or(tag)
}

/// The sound of `text`: its rate and mono 16-bit samples. A missing voice is installed for next
/// time; the phone says this one itself.
fn say_one(text: &str, language: &str) -> Result<(u32, Vec<u8>), String> {
    let voice = speak::voice_for(text, primary(language));
    if !assets::Need::Speak(voice).installed() {
        static FETCHING: AtomicBool = AtomicBool::new(false);
        if !FETCHING.swap(true, Ordering::SeqCst) {
            std::thread::spawn(move || {
                let _ = assets::ensure(assets::Need::Speak(voice), &|_| {}, &|| false);
                FETCHING.store(false, Ordering::SeqCst);
            });
        }
        return Err("The voice is being installed".into());
    }
    let wav = speak::synthesize(text, voice)?;
    let (samples, rate) = audio::read_wav(&wav).ok_or("The voice made no sound")?;
    Ok((rate, audio::to_pcm16(&samples)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_only_speech() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut speech = Speech::new(move |v| tx.send(v).unwrap());
        assert!(!speech.handle(&json!({ "type": "tasks:list" })));
        // Sound and an end for something that never started are ignored.
        assert!(speech.handle(&json!({ "type": "speech:audio", "id": 4, "data": "AAA=" })));
        assert!(speech.handle(&json!({ "type": "speech:stop", "id": 4, "keep": true })));
        assert!(rx.try_recv().is_err());
        assert_eq!(primary("en-GB"), "en");
    }

    /// `XDG_DATA_HOME=$(mktemp -d) cargo test --release installs_every_language -- --ignored --nocapture`:
    /// fetches Piper, every voice and a small model, and lets the one hear the others.
    #[test]
    #[ignore = "downloads 400 MB"]
    #[cfg(all(feature = "dictation", target_os = "linux"))]
    fn installs_every_language() {
        let model = assets::Model::Base;
        crate::voice::configure(crate::voice::Config { model, language: String::new() });
        assets::ensure(assets::Need::Hear(model), &|_| {}, &|| false).unwrap();
        for (language, text, word) in [
            ("en", "All of the tests have passed and it is ready.", "tests"),
            ("de", "Alle Tests sind fertig und das Programm ist bereit.", "programm"),
            ("es", "Todas las pruebas han pasado y el programa está listo.", "pruebas"),
            ("fr", "Tous les tests ont réussi et le programme est prêt.", "programme"),
            ("pl", "Wszystkie testy przeszły i program jest już gotowy.", "testy"),
        ] {
            assert_eq!(speak::voice_for(text, ""), language);
            assets::ensure(assets::Need::Speak(language), &|_| {}, &|| false).unwrap();
            let (rate, pcm) = say_one(text, "").unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            let session = hear::Session::start(language, move |heard| { let _ = tx.send(heard); }).unwrap();
            session.push(audio::resample(&audio::from_pcm16(&pcm), rate, audio::RATE));
            session.finish();
            let heard = rx.iter().find_map(|h| if let hear::Heard::Final(text) = h { Some(text) } else { None }).unwrap();
            println!("{language}: {heard}");
            assert!(heard.to_lowercase().contains(word), "{heard}");
        }
    }

    /// `ACRUX_TEST_SPEECH=<16 kHz mono s16le file> cargo test --release serves_a_phone -- --ignored --nocapture`,
    /// with the model and the voice installed.
    #[test]
    #[ignore = "needs the model, the voice and a recording"]
    fn serves_a_phone() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut speech = Speech::new(move |v| { let _ = tx.send(v); });
        let next = || rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
        speech.handle(&json!({ "type": "speech:start", "id": 7, "language": "en-US" }));
        while next()["state"] != "ready" {}
        for chunk in std::fs::read(std::env::var("ACRUX_TEST_SPEECH").unwrap()).unwrap().chunks(3200) {
            speech.handle(&json!({ "type": "speech:audio", "id": 7, "data": STANDARD.encode(chunk) }));
        }
        speech.handle(&json!({ "type": "speech:stop", "id": 7, "keep": true }));
        let last = std::iter::from_fn(|| Some(next())).find(|v| v["state"] == "final").unwrap();
        println!("{last}");
        assert!(!last["text"].as_str().unwrap().is_empty());
        speech.handle(&json!({ "type": "speech:say", "id": 8, "text": "The build is done.", "language": "" }));
        let said = next();
        assert!(said["id"] == 8 && said["rate"] == 22050 && said["data"].as_str().unwrap().len() > 20_000);
    }
}
