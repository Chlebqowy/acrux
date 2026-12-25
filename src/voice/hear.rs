//! Audio to text with whisper.cpp. A [`Session`] takes 16 kHz samples while someone talks and
//! reports the words so far about once a second, then the whole text. The model is loaded for a
//! session and dropped after it, so it costs no memory in between.

/// What a session reports, on its own thread.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// The microphone is open (from `mic`).
    Ready,
    /// Something to wait for, such as the model being installed; empty: it is over.
    Notice(String),
    /// How loud it is, 0 to 1 (from `mic`).
    Level(f32),
    Partial(String),
    /// The session is over; empty when nothing was said.
    Final(String),
    Failed(String),
}

/// Whether this build and processor can do it at all (the model may still have to be fetched).
pub fn supported() -> bool {
    // whisper.cpp is built for these (`GGML_NATIVE=OFF`) and would crash without them.
    #[cfg(target_arch = "x86_64")]
    let processor = ["avx2", "fma", "f16c", "bmi2"].into_iter().zip([
        std::arch::is_x86_feature_detected!("avx2"),
        std::arch::is_x86_feature_detected!("fma"),
        std::arch::is_x86_feature_detected!("f16c"),
        std::arch::is_x86_feature_detected!("bmi2"),
    ]).all(|(_, has)| has);
    #[cfg(not(target_arch = "x86_64"))]
    let processor = true;
    cfg!(all(feature = "dictation", not(target_os = "android"))) && processor
}

#[cfg(all(feature = "dictation", not(target_os = "android")))]
pub use whisper::Session;

#[cfg(all(feature = "dictation", not(target_os = "android")))]
mod whisper {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{Receiver, Sender, channel};

    use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState};

    use super::Heard;
    use crate::voice::audio::{RATE, rms};

    const SECOND: usize = RATE as usize;
    /// Whisper looks at 30 s at a time; longer speech is settled in parts, cut at a pause.
    const PART: usize = 25 * SECOND;
    /// Quieter than this all along: nobody spoke (whisper would invent words).
    const SPEECH: f32 = 0.004;

    enum Message {
        Audio(Vec<f32>),
        Finish,
    }

    /// One stretch of listening. Dropping it drops what was said.
    #[derive(Clone)]
    pub struct Session {
        send: Sender<Message>,
        /// Cuts a look at the words so far short: the whole text is wanted now.
        hurry: Arc<AtomicBool>,
    }

    impl Session {
        /// Starts at once; the model loads while the first words are spoken. `language` is a
        /// code like "en"; empty or unknown to whisper: it finds out.
        pub fn start(language: &str, on: impl Fn(Heard) + Send + 'static) -> Result<Self, String> {
            if !super::supported() {
                return Err("This computer’s processor is too old for speech recognition".into());
            }
            let model = crate::voice::assets::model(crate::voice::config().model).filter(|m| m.exists()).ok_or("The speech model isn’t installed")?;
            let (send, receive) = channel();
            let hurry = Arc::new(AtomicBool::new(false));
            let asked = hurry.clone();
            let language = whisper_rs::get_lang_id(language).and_then(whisper_rs::get_lang_str);
            std::thread::Builder::new()
                .name("acrux-hear".into())
                .spawn(move || {
                    let made = Hearing::load(&model.to_string_lossy(), language, asked);
                    match made.and_then(|hearing| hearing.run(&receive, &on)) {
                        Ok(Some(text)) => on(Heard::Final(text)),
                        Ok(None) => {}
                        Err(why) => on(Heard::Failed(why)),
                    }
                })
                .map_err(|e| e.to_string())?;
            Ok(Self { send, hurry })
        }

        pub fn push(&self, samples: Vec<f32>) {
            let _ = self.send.send(Message::Audio(samples));
        }

        /// No more audio: [`Heard::Final`] follows.
        pub fn finish(&self) {
            self.hurry.store(true, Ordering::Relaxed);
            let _ = self.send.send(Message::Finish);
        }
    }

    struct Hearing {
        state: WhisperState,
        /// The settled parts.
        text: String,
        samples: Vec<f32>,
        /// What is spoken: chosen, or once enough of it was heard to tell; finding out takes as long again.
        language: Option<&'static str>,
        hurry: Arc<AtomicBool>,
    }

    impl Hearing {
        fn load(model: &str, language: Option<&'static str>, hurry: Arc<AtomicBool>) -> Result<Self, String> {
            // Its log would go to stderr; without a log backend the hooks drop it.
            whisper_rs::install_logging_hooks();
            let mut parameters = WhisperContextParameters::default();
            parameters.use_gpu(false);
            let context = WhisperContext::new_with_params(model, parameters).map_err(|e| format!("The speech model didn’t load: {e}"))?;
            let state = context.create_state().map_err(|e| format!("The speech model didn’t start: {e}"))?;
            Ok(Self { state, text: String::new(), samples: Vec::new(), language, hurry })
        }

        /// The whole text, or `None` when the session was dropped.
        fn run(mut self, receive: &Receiver<Message>, on: &dyn Fn(Heard)) -> Result<Option<String>, String> {
            let mut looked_at = 0;
            loop {
                let Ok(first) = receive.recv() else { return Ok(None) };
                let mut finish = false;
                for message in std::iter::once(first).chain(receive.try_iter()) {
                    match message {
                        Message::Audio(samples) => self.samples.extend(samples),
                        Message::Finish => finish = true,
                    }
                }
                while self.samples.len() > PART {
                    let cut = pause(&self.samples[..PART]);
                    let rest = self.samples.split_off(cut);
                    let part = self.recognise(true)?;
                    push_words(&mut self.text, &part);
                    self.samples = rest;
                    looked_at = 0;
                }
                if finish {
                    let last = self.recognise(true)?;
                    push_words(&mut self.text, &last);
                    return Ok(Some(self.text));
                }
                if self.samples.len() >= looked_at + SECOND {
                    looked_at = self.samples.len();
                    let mut text = self.text.clone();
                    push_words(&mut text, &self.recognise(false)?);
                    if self.hurry.load(Ordering::Relaxed) {
                        continue;
                    }
                    if !text.is_empty() {
                        on(Heard::Partial(text));
                    }
                }
            }
        }

        /// The words in `samples`; unless `whole`, [`Session::finish`] cuts it short.
        fn recognise(&mut self, whole: bool) -> Result<String, String> {
            if self.samples.len() < SECOND / 5 || !self.samples.chunks(SECOND / 10).any(|c| rms(c) > SPEECH) {
                return Ok(String::new());
            }
            let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
            let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
            params.set_n_threads((cores / 2).clamp(1, 6) as i32);
            params.set_language(Some(self.language.unwrap_or("auto")));
            // As much of its 30 s window (1500 steps) as there is sound, with some room.
            params.set_audio_ctx(((self.samples.len() * 50).div_ceil(SECOND) as i32 + 100).clamp(400, 1500));
            if !whole {
                let hurry = self.hurry.clone();
                // Only sound with exactly this boxed type: the crate casts the pointer back to it.
                params.set_abort_callback_safe::<_, Box<dyn FnMut() -> bool>>(Some(Box::new(move || hurry.load(Ordering::Relaxed)) as Box<dyn FnMut() -> bool>));
            }
            params.set_no_context(true);
            params.set_no_timestamps(true);
            params.set_suppress_blank(true);
            params.set_suppress_nst(true);
            params.set_print_special(false);
            params.set_print_progress(false);
            params.set_print_realtime(false);
            params.set_print_timestamps(false);
            // Whisper refuses less than a second.
            let mut samples = self.samples.clone();
            samples.resize(samples.len().max(SECOND + SECOND / 10), 0.0);
            let done = self.state.full(params, &samples);
            if !whole && self.hurry.load(Ordering::Relaxed) {
                return Ok(String::new());
            }
            done.map_err(|e| format!("Speech recognition failed: {e}"))?;
            if self.language.is_none() && self.samples.len() > 4 * SECOND {
                self.language = whisper_rs::get_lang_str(self.state.full_lang_id_from_state());
            }
            let mut text = String::new();
            for segment in self.state.as_iter() {
                if segment.no_speech_probability() < 0.7 && let Ok(part) = segment.to_str_lossy() {
                    push_words(&mut text, &part);
                }
            }
            Ok(text)
        }
    }

    /// The quietest moment of the last few seconds.
    fn pause(samples: &[f32]) -> usize {
        let step = SECOND / 5;
        let from = samples.len().saturating_sub(6 * SECOND);
        samples[from..]
            .chunks_exact(step)
            .enumerate()
            .min_by(|(_, a), (_, b)| rms(a).total_cmp(&rms(b)))
            .map_or(samples.len(), |(i, _)| from + i * step + step / 2)
    }

    /// `part` after `text`, without whisper's notes on sounds: "[BLANK_AUDIO]", "(music)", "♪".
    pub(super) fn push_words(text: &mut String, part: &str) {
        let part = part.trim().trim_matches('♪').trim();
        let note = |open, close| part.starts_with(open) && part.ends_with(close) && part.matches(open).count() == 1;
        if part.is_empty() || note('[', ']') || note('(', ')') || note('*', '*') {
            return;
        }
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(part);
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn long_speech_is_cut_at_a_pause_and_notes_are_left_out() {
            let mut samples = vec![0.3; PART];
            let quiet = PART - 3 * SECOND;
            samples[quiet..quiet + SECOND / 2].fill(0.0);
            assert!((quiet..quiet + SECOND / 2).contains(&pause(&samples)));
            let mut text = String::new();
            for part in [" Hello", "[BLANK_AUDIO]", "(music) ", " there (again)", "♪ ♪"] {
                push_words(&mut text, part);
            }
            assert_eq!(text, "Hello there (again)");
        }

        /// `ACRUX_TEST_SPEECH=<16 kHz mono s16le file> cargo test --release hears_a -- --ignored --nocapture`,
        /// with the model installed.
        #[test]
        #[ignore = "needs the model and a recording"]
        fn hears_a_recording() {
            let raw = std::fs::read(std::env::var("ACRUX_TEST_SPEECH").unwrap()).unwrap();
            let samples = crate::voice::audio::from_pcm16(&raw);
            let (send, receive) = channel();
            let session = Session::start("", move |heard| send.send(heard).unwrap()).unwrap();
            for chunk in samples.chunks(SECOND / 10) {
                session.push(chunk.to_vec());
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            let asked = std::time::Instant::now();
            session.finish();
            loop {
                let heard = receive.recv_timeout(std::time::Duration::from_secs(60)).unwrap();
                println!("{:?} {heard:?}", asked.elapsed());
                if matches!(heard, Heard::Final(_) | Heard::Failed(_)) {
                    break;
                }
            }
        }
    }
}
