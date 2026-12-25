//! Dictating a message and having replies read aloud, on this computer (`crate::voice`). Copied
//! from Naron's `android-egui/src/voice.rs`: the microphone takes Send's place while the draft is
//! empty and listening turns the composer into the voice panel (`panel.rs`); the loudspeaker beside
//! the image button switches reading aloud on and off. `settings.rs` picks the model and language.

pub mod panel;
pub mod settings;
mod speech_text;
mod wave;

pub(crate) use super::fx::mix;

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use egui::Context;

use super::{Acrux, fx};
use crate::orbit::core::Cmd;
use crate::orbit::state::{AppState, StreamItem};
use crate::voice::hear::{self, Heard};
use crate::voice::speak::{self, Spoken};
use crate::voice::{self as engine, Listening};
use speech_text::SpeechText;
use wave::Wave;

/// What the voice commands do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Do {
    /// Opens the microphone, or closes it and keeps the text.
    Dictate,
    Send,
    Cancel,
    ReadAloud,
    Quiet,
    SpeakLast,
    Settings,
}

/// What happens with the text once listening ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Then {
    Insert,
    Send,
}

/// The last look at the sound can take this long with a big model.
const FINISH_WAIT: Duration = Duration::from_secs(90);

/// Someone who was silent this long has finished (seconds).
const PAUSE: f64 = 1.5;
/// Finished too when no new words come for this long, in a room that is never silent.
const STALE: f64 = 4.0;

/// One stretch of listening.
#[derive(Debug, Clone)]
pub struct Dictation {
    pub tab: u64,
    pub heard: String,
    pub wave: Wave,
    /// The microphone is open.
    pub ready: bool,
    /// The effects clock when it opened (its entrance).
    pub since: f64,
    then: Then,
    /// What there is to wait for before the microphone opens.
    pub notice: String,
    /// The language listened for: its short code, and its name.
    pub language: (String, String),
    /// The effects clock when `heard` last changed.
    changed: f64,
    finishing: Option<Instant>,
}

impl Dictation {
    pub fn finishing(&self) -> bool {
        self.finishing.is_some()
    }

    /// The speaker is done, as far as can be heard.
    fn over(&self, now: f64) -> bool {
        let same = now - self.changed;
        !self.finishing() && !self.heard.trim().is_empty() && (same > STALE || (same > 0.6 && self.wave.quiet(now).is_some_and(|s| s > PAUSE)))
    }

    fn new(tab: u64, since: f64, language: &str) -> Self {
        Self {
            tab,
            heard: String::new(),
            wave: Wave::default(),
            ready: false,
            since,
            then: Then::Insert,
            notice: String::new(),
            language: label(language),
            changed: since,
            finishing: None,
        }
    }
}

/// A language's short code and its name.
fn label(code: &str) -> (String, String) {
    match engine::LANGUAGES.iter().find(|(c, _)| *c == code) {
        Some((code, name)) => (code.to_uppercase(), (*name).to_owned()),
        None => ("Auto".to_owned(), "automatic".to_owned()),
    }
}

/// Follows the conversation in front and hands over new sentences.
#[derive(Default)]
struct Reader {
    tab: u64,
    session: String,
    item: usize,
    text: SpeechText,
    /// Reading from here on; off = catch up silently first.
    following: bool,
}

impl Reader {
    /// The sentences that are new since the last call, and whether the user said something new.
    fn read(&mut self, tab: u64, session: &str, items: &[StreamItem]) -> (Vec<String>, bool) {
        // A session gets its id with its first message; another id is another conversation.
        let same = self.tab == tab && (self.session == session || self.session.is_empty()) && self.item <= items.len();
        if !self.following || !same {
            *self = Self { tab, session: session.to_owned(), item: items.len().saturating_sub(1), text: SpeechText::default(), following: true };
            if let Some(StreamItem::Assistant { markdown, .. }) = items.last() {
                self.text.skip(markdown);
            } else {
                self.item = items.len();
            }
        }
        session.clone_into(&mut self.session);
        let (mut out, mut asked) = (Vec::new(), false);
        while let Some(item) = items.get(self.item) {
            match item {
                StreamItem::Assistant { markdown, streaming, .. } => {
                    out.extend(std::iter::from_fn(|| self.text.next(markdown, !streaming)));
                    // Finished or not, more can still be added to the last one.
                    if self.item + 1 == items.len() {
                        break;
                    }
                }
                StreamItem::User { .. } => {
                    out.clear();
                    asked = true;
                }
                _ => {}
            }
            self.item += 1;
            self.text = SpeechText::default();
        }
        (out, asked)
    }
}

enum Event {
    Heard(Heard),
    Spoken(Spoken),
    /// About a model being installed from the settings.
    Notice(String),
}

pub struct Voice {
    pub dictation: Option<Dictation>,
    listening: Option<Listening>,
    pub speaking: bool,
    /// The settings are open.
    pub settings: bool,
    /// Something being installed, for the settings.
    notice: String,
    reader: Reader,
    /// Events of an earlier dictation or speech are ignored.
    heard_id: u64,
    spoken_id: u64,
    send: Sender<(u64, Event)>,
    events: Receiver<(u64, Event)>,
    applied: Option<engine::Config>,
    demo: bool,
}

impl Default for Voice {
    fn default() -> Self {
        let (send, events) = channel();
        Self {
            dictation: None,
            listening: None,
            speaking: false,
            settings: false,
            notice: String::new(),
            reader: Reader::default(),
            heard_id: 0,
            spoken_id: 0,
            send,
            events,
            applied: None,
            demo: false,
        }
    }
}

/// What the composer shows of it.
#[derive(Default)]
pub struct View {
    pub dictation: Option<Dictation>,
    pub speaking: bool,
    pub read_aloud: bool,
}

/// `draft` with `heard` after it.
fn joined(draft: &str, heard: &str) -> String {
    let gap = if draft.is_empty() || draft.ends_with(char::is_whitespace) { "" } else { " " };
    format!("{draft}{gap}{}", heard.trim())
}

impl Acrux {
    pub fn voice_view(&self, tab: u64) -> View {
        View {
            dictation: self.voice.dictation.as_ref().filter(|d| d.tab == tab).cloned(),
            speaking: self.voice.speaking,
            read_aloud: self.prefs.read_aloud,
        }
    }

    pub fn voice(&mut self, what: Do) {
        match what {
            Do::Dictate if self.voice.dictation.is_some() => self.end_dictation(Some(Then::Insert)),
            Do::Dictate => self.start_dictation(),
            Do::Send => self.end_dictation(Some(Then::Send)),
            Do::Cancel => self.end_dictation(None),
            Do::ReadAloud => self.set_read_aloud(!self.prefs.read_aloud),
            Do::Quiet => self.set_read_aloud(false),
            Do::SpeakLast => self.speak_last_reply(),
            Do::Settings => self.voice.settings = !self.voice.settings,
        }
        self.ctx.request_repaint();
    }

    fn start_dictation(&mut self) {
        let Some(tab) = self.focused().filter(|t| t.agent().is_some()).map(|t| t.id) else {
            self.set_toast("Open a conversation to dictate into");
            return;
        };
        if !hear::supported() {
            self.set_toast("This computer or build of Acrux can’t recognise speech");
            return;
        }
        self.hush();
        self.voice.heard_id += 1;
        let (id, send, ctx) = (self.voice.heard_id, self.voice.send.clone(), self.ctx.clone());
        self.voice.dictation = Some(Dictation::new(tab, fx::Fx::of(&self.ctx).time, &self.prefs.speech.language));
        if self.demo.is_some() {
            return;
        }
        engine::configure(self.prefs.speech.clone());
        match engine::listen(move |heard| {
            let _ = send.send((id, Event::Heard(heard)));
            ctx.request_repaint();
        }) {
            Ok(listening) => self.voice.listening = Some(listening),
            Err(why) => {
                self.voice.dictation = None;
                self.set_toast(why);
            }
        }
    }

    /// Stops listening: with the text, or (`None`) dropping it.
    fn end_dictation(&mut self, then: Option<Then>) {
        let Some(d) = &mut self.voice.dictation else { return };
        let listening = self.voice.listening.take();
        match then {
            Some(then) => {
                d.then = then;
                if let Some(listening) = listening {
                    d.finishing = Some(Instant::now());
                    listening.finish();
                } else if d.finishing.is_none() {
                    self.finish_dictation(None);
                }
            }
            None => {
                self.voice.dictation = None;
                self.voice.heard_id += 1;
                self.focus_composer = true;
            }
        }
    }

    /// The recogniser is done; `problem` is only worth a word when nothing was heard.
    fn finish_dictation(&mut self, problem: Option<&str>) {
        self.voice.listening = None;
        self.voice.heard_id += 1;
        let Some(d) = self.voice.dictation.take() else { return };
        self.focus_composer = true;
        if d.heard.trim().is_empty() {
            if let Some(problem) = problem {
                self.set_toast(problem);
            }
            return;
        }
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == d.tab) else { return };
        tab.draft = joined(&tab.draft, &d.heard);
        tab.history_pos = None;
        // Spoken text is a message, never a command.
        if d.then == Then::Send && tab.images.ready() && !tab.draft.trim_start().starts_with(['/', '!']) {
            let text = std::mem::take(&mut tab.draft);
            let message = tab.images.attach_to(&text);
            tab.stash.clear();
            tab.send(Cmd::Submit(message));
        }
    }

    fn set_read_aloud(&mut self, on: bool) {
        if on && !speak::supported() {
            self.set_toast("Acrux has no voice for this system");
            return;
        }
        if !on {
            self.hush();
        }
        let changed = self.prefs.read_aloud != on;
        self.prefs.read_aloud = on;
        self.voice.reader.following = false;
        if changed {
            self.set_toast(if on { "Replies are read aloud" } else { "Replies stay silent" });
            if self.demo.is_none() {
                self.prefs.save();
            }
        }
    }

    /// `/speak`: the last reply, whether or not replies are read aloud.
    fn speak_last_reply(&mut self) {
        let reply = self.active_state().and_then(|s| {
            s.items.iter().rev().find_map(|item| match item {
                StreamItem::Assistant { markdown, .. } if !markdown.trim().is_empty() => Some(markdown.clone()),
                _ => None,
            })
        });
        let Some(reply) = reply else {
            self.set_toast("No reply to read yet");
            return;
        };
        self.hush();
        let mut speech = SpeechText::default();
        let sentences: Vec<_> = std::iter::from_fn(|| speech.next(&reply, true)).collect();
        if sentences.is_empty() {
            self.set_toast("The last reply is only code");
        }
        self.say(sentences);
    }

    fn say(&mut self, sentences: Vec<String>) {
        if sentences.is_empty() || self.demo.is_some() || !speak::supported() {
            return;
        }
        engine::configure(self.prefs.speech.clone());
        for text in sentences {
            let (id, send, ctx) = (self.voice.spoken_id, self.voice.send.clone(), self.ctx.clone());
            speak::say(text, move |spoken| {
                let _ = send.send((id, Event::Spoken(spoken)));
                ctx.request_repaint();
            });
        }
    }

    fn hush(&mut self) {
        speak::hush();
        self.voice.spoken_id += 1;
        self.voice.speaking = false;
    }

    /// Installs the chosen model now, not only when it is first needed.
    fn install_model(&mut self) {
        if self.demo.is_some() {
            return;
        }
        let (send, ctx, model) = (self.voice.send.clone(), self.ctx.clone(), self.prefs.speech.model);
        std::thread::spawn(move || {
            let tell = |text: String| {
                let _ = send.send((0, Event::Notice(text)));
                ctx.request_repaint();
            };
            if let Err(why) = engine::assets::ensure(engine::assets::Need::Hear(model), &tell, &|| false) {
                tell(why);
            }
        });
    }
}

/// Once per frame.
pub fn poll(acrux: &mut Acrux, ctx: &Context) {
    if acrux.demo.is_some() {
        if !acrux.voice.demo {
            acrux.voice.demo = true;
            demo(acrux, fx::Fx::of(ctx).time);
        }
        if let Some(d) = &mut acrux.voice.dictation {
            d.wave = Wave::speaking(fx::Fx::of(ctx).time);
        }
    }
    if acrux.voice.applied.as_ref() != Some(&acrux.prefs.speech) {
        acrux.voice.applied = Some(acrux.prefs.speech.clone());
        engine::configure(acrux.prefs.speech.clone());
    }
    let now = fx::Fx::of(ctx).time;
    while let Ok((id, event)) = acrux.voice.events.try_recv() {
        match event {
            Event::Heard(heard) if id == acrux.voice.heard_id => take_heard(acrux, heard, now),
            Event::Spoken(spoken) if id == acrux.voice.spoken_id => match spoken {
                Spoken::Started => acrux.voice.speaking = true,
                Spoken::Done => acrux.voice.speaking = false,
                Spoken::Notice(text) if text.is_empty() => {}
                Spoken::Notice(text) => acrux.set_toast(text),
                Spoken::Failed(why) => {
                    acrux.set_read_aloud(false);
                    acrux.set_toast(why);
                }
            },
            Event::Notice(text) => acrux.voice.notice = text,
            Event::Heard(_) | Event::Spoken(_) => {}
        }
    }
    if let Some(d) = &acrux.voice.dictation {
        let tab = d.tab;
        if !acrux.tabs.iter().any(|t| t.id == tab) {
            acrux.end_dictation(None);
        } else if d.finishing.is_some_and(|since| since.elapsed() > FINISH_WAIT) {
            acrux.finish_dictation(Some("Speech recognition took too long"));
        } else if acrux.prefs.speech_auto_send && acrux.demo.is_none() && d.over(now) {
            acrux.end_dictation(Some(Then::Send));
        }
    }
    read_aloud(acrux);
}

fn take_heard(acrux: &mut Acrux, heard: Heard, now: f64) {
    let Some(d) = &mut acrux.voice.dictation else { return };
    match heard {
        Heard::Ready => {
            d.ready = true;
            d.notice.clear();
        }
        Heard::Notice(text) => d.notice = text,
        Heard::Level(level) => d.wave.push(now, level),
        Heard::Partial(text) => {
            if d.heard != text {
                d.changed = now;
            }
            d.heard = text;
        }
        Heard::Final(text) => {
            d.heard = text;
            acrux.finish_dictation(Some("Didn’t hear anything"));
        }
        Heard::Failed(why) => {
            // Half a message is for the user to look at.
            d.then = Then::Insert;
            acrux.finish_dictation(Some(&why));
        }
    }
}

fn read_aloud(acrux: &mut Acrux) {
    if !acrux.prefs.read_aloud || acrux.voice.dictation.is_some() || acrux.demo.is_some() {
        acrux.voice.reader.following = false;
        return;
    }
    let Some(tab) = acrux.focused().filter(|t| t.agent().is_some()).map(|t| t.id) else { return };
    let Some(state) = acrux.active_state() else { return };
    let state: &AppState = &state;
    let (sentences, asked) = acrux.voice.reader.read(tab, state.session_id.as_deref().unwrap_or_default(), &state.items);
    if asked {
        acrux.hush();
    }
    acrux.say(sentences);
}

/// `ACRUX_DEMO_VOICE=listening|dictated|speaking|settings`, for screenshots.
fn demo(acrux: &mut Acrux, time: f64) {
    let Ok(state) = std::env::var("ACRUX_DEMO_VOICE") else { return };
    let Some(tab) = acrux.focused().map(|t| t.id) else { return };
    let heard = match state.as_str() {
        "listening" => "",
        "dictated" => "Look at the parser again, the second test still fails when the file ends inside a quoted string",
        "settings" => {
            acrux.voice.settings = true;
            return;
        }
        _ => {
            acrux.voice.speaking = true;
            acrux.prefs.read_aloud = true;
            return;
        }
    };
    acrux.voice.dictation = Some(Dictation { heard: heard.to_owned(), wave: Wave::speaking(time), ready: true, ..Dictation::new(tab, time - 5.0, "") });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn user() -> StreamItem {
        StreamItem::User { text: "hi".into(), timestamp: String::new(), delivered: true }
    }

    fn reply(text: &str, streaming: bool) -> StreamItem {
        StreamItem::Assistant {
            thought: Arc::default(),
            thought_expanded: false,
            thought_seconds: None,
            markdown: Arc::new(text.to_owned()),
            streaming,
            elapsed_secs: None,
        }
    }

    #[test]
    fn only_new_sentences_are_read() {
        let mut reader = Reader::default();
        let mut items = vec![user(), reply("Old. And the start", true)];
        assert_eq!(reader.read(1, "a", &items), (vec![], false));
        items[1] = reply("Old. And the start of one. Next. Unfin", true);
        assert_eq!(reader.read(1, "a", &items).0, ["of one.", "Next."]);
        items[1] = reply("Old. And the start of one. Next. Unfin", false);
        assert_eq!(reader.read(1, "a", &items).0, ["Unfin"]);
        assert!(reader.read(1, "a", &items).0.is_empty());
        // The next question stops the voice, and its reply is read from the start.
        items.extend([user(), reply("Sure. Mo", true)]);
        assert_eq!(reader.read(1, "a", &items), (vec!["Sure.".to_owned()], true));
        // Another tab's or session's history stays silent.
        assert!(reader.read(2, "b", &items).0.is_empty());
        assert!(reader.read(2, "c", &items[..2]).0.is_empty());
    }

    #[test]
    fn a_new_conversation_is_read_from_its_start() {
        let mut reader = Reader::default();
        assert!(reader.read(1, "", &[]).0.is_empty());
        assert_eq!(reader.read(1, "new", &[user(), reply("Hello there. ", true)]).0, ["Hello there."]);
    }

    #[test]
    fn a_pause_after_words_ends_the_message() {
        let mut d = Dictation::new(1, 0.0, "");
        for i in 0..40 {
            d.wave.push(f64::from(i) * 0.05, if i % 8 < 4 { 0.7 } else { 0.1 });
        }
        assert!(!d.over(9.0), "nothing was understood");
        (d.heard, d.changed) = ("hello".into(), 2.0);
        assert!(!d.over(2.8) && d.over(3.6));
        d.finishing = Some(Instant::now());
        assert!(!d.over(9.0));
    }

    #[test]
    fn heard_text_goes_after_the_draft() {
        assert_eq!(joined("", " hello "), "hello");
        assert_eq!(joined("Fix this:", "the parser"), "Fix this: the parser");
        assert_eq!(joined("a\n", "b"), "a\nb");
    }
}
