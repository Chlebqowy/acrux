//! Speech in and out, on this computer: [`hear`] turns audio into text with whisper.cpp, [`mic`]
//! feeds it this computer's microphone, and [`speak`] reads text with a voice ([`audio`] plays
//! it). A linked phone uses both through `orbit::remote::speech` with its own microphone and
//! loudspeaker. Nothing runs or is downloaded ([`assets`]) before it is first used, and no
//! audio leaves the computer or is stored.

pub mod assets;
pub mod audio;
pub mod hear;
#[cfg(all(feature = "dictation", not(target_os = "android")))]
mod mic;
pub mod speak;

/// The user's choices, for the microphone here and for a linked phone.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Config {
    pub model: assets::Model,
    /// The spoken language as a code like "en"; empty: whatever is heard.
    pub language: String,
}

static CONFIG: std::sync::Mutex<Option<Config>> = std::sync::Mutex::new(None);

pub fn config() -> Config {
    CONFIG.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone().unwrap_or_default()
}

pub fn configure(config: Config) {
    *CONFIG.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(config);
}

/// Offered for dictation (whisper knows more, less well), as Naron lists them: in their own words
/// where the fonts have the letters.
pub const LANGUAGES: [(&str, &str); 24] = [
    ("ar", "Arabic"),
    ("cs", "Čeština"),
    ("da", "Dansk"),
    ("de", "Deutsch"),
    ("el", "Ελληνικά"),
    ("en", "English"),
    ("es", "Español"),
    ("fi", "Suomi"),
    ("fr", "Français"),
    ("hi", "Hindi"),
    ("hu", "Magyar"),
    ("id", "Bahasa Indonesia"),
    ("it", "Italiano"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("nl", "Nederlands"),
    ("pl", "Polski"),
    ("pt", "Português"),
    ("ro", "Română"),
    ("ru", "Русский"),
    ("sv", "Svenska"),
    ("tr", "Türkçe"),
    ("uk", "Українська"),
    ("zh", "Chinese"),
];

/// Listens to this computer's microphone.
#[cfg(all(feature = "dictation", not(target_os = "android")))]
pub fn listen(on: impl Fn(hear::Heard) + Send + Sync + 'static) -> Result<mic::Listening, String> {
    mic::listen(on)
}

#[cfg(all(feature = "dictation", not(target_os = "android")))]
pub use mic::Listening;

#[cfg(not(all(feature = "dictation", not(target_os = "android"))))]
pub struct Listening;

#[cfg(not(all(feature = "dictation", not(target_os = "android"))))]
impl Listening {
    pub fn finish(self) {}
}

#[cfg(not(all(feature = "dictation", not(target_os = "android"))))]
pub fn listen(_on: impl Fn(hear::Heard) + Send + Sync + 'static) -> Result<Listening, String> {
    Err("This build of Acrux has no dictation".into())
}
