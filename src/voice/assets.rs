//! The files speech needs: a whisper model and, on Linux, Piper and a voice per language. Each is
//! fetched the first time it is used, checked against its SHA-256 and kept in Acrux's data folder.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::cell::Cell;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use ring::digest;

struct File {
    url: &'static str,
    /// Its name in the voice folder; an archive's folder.
    name: &'static str,
    sha256: &'static str,
    bytes: u64,
    archive: bool,
}

/// Whisper's models (MIT), all multilingual: bigger ones hear better and take longer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Model {
    Tiny,
    #[default]
    Base,
    Small,
    Turbo,
}

const MODELS: [File; 4] = [
    File {
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny-q5_1.bin",
        name: "ggml-tiny-q5_1.bin",
        sha256: "818710568da3ca15689e31a743197b520007872ff9576237bda97bd1b469c3d7",
        bytes: 32_152_673,
        archive: false,
    },
    File {
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base-q5_1.bin",
        name: "ggml-base-q5_1.bin",
        sha256: "422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898",
        bytes: 59_707_625,
        archive: false,
    },
    File {
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin",
        name: "ggml-small-q5_1.bin",
        sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
        bytes: 190_085_487,
        archive: false,
    },
    File {
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin",
        name: "ggml-large-v3-turbo-q5_0.bin",
        sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
        bytes: 574_041_195,
        archive: false,
    },
];

impl Model {
    pub const ALL: [Self; 4] = [Self::Tiny, Self::Base, Self::Small, Self::Turbo];

    pub fn label(self) -> &'static str {
        match self {
            Self::Tiny => "Tiny",
            Self::Base => "Base",
            Self::Small => "Small",
            Self::Turbo => "Large turbo",
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            Self::Tiny => "Fastest, makes the most mistakes",
            Self::Base => "Fast and good for clear speech",
            Self::Small => "Better with accents and other languages",
            Self::Turbo => "Most accurate, needs a fast processor",
        }
    }
}

/// MIT; it carries espeak-ng (GPL-3.0) and runs as a program of its own.
#[cfg(target_arch = "aarch64")]
const PIPER: File = File {
    url: "https://github.com/rhasspy/piper/releases/download/2023.11.14-2/piper_linux_aarch64.tar.gz",
    name: "piper",
    sha256: "fea0fd2d87c54dbc7078d0f878289f404bd4d6eea6e7444a77835d1537ab88eb",
    bytes: 26_004_717,
    archive: true,
};
#[cfg(not(target_arch = "aarch64"))]
const PIPER: File = File {
    url: "https://github.com/rhasspy/piper/releases/download/2023.11.14-2/piper_linux_x86_64.tar.gz",
    name: "piper",
    sha256: "a50cb45f355b7af1f6d758c1b360717877ba0a398cc8cbe6d2a7a3a26e225992",
    bytes: 26_460_462,
    archive: true,
};

/// The model and its settings, by language; each comment says what it was trained on. Pinned to
/// v1.0.0: the settings on `main` make this Piper abort ("Phonemes must be one codepoint").
const VOICES: [(&str, [File; 2]); 5] = [
    // LJ Speech: public domain
    ("en", [
        File {
            url: "https://huggingface.co/rhasspy/piper-voices/resolve/v1.0.0/en/en_US/ljspeech/medium/en_US-ljspeech-medium.onnx",
            name: "en_US-ljspeech-medium.onnx",
            sha256: "6f52a751e2349abe7a76735eb09dc1875298c77ea2342ffd2fef79ff81b87f22",
            bytes: 63_531_379,
            archive: false,
        },
        File {
            url: "https://huggingface.co/rhasspy/piper-voices/resolve/v1.0.0/en/en_US/ljspeech/medium/en_US-ljspeech-medium.onnx.json",
            name: "en_US-ljspeech-medium.onnx.json",
            sha256: "141d612cc0a95ed7efc1ca936b845c2364967f2e9217c5dbfcf69fc4d6c65860",
            bytes: 4_972,
            archive: false,
        },
    ]),
    // Thorsten-Voice: CC0
    ("de", [
        File {
            url: "https://huggingface.co/rhasspy/piper-voices/resolve/v1.0.0/de/de_DE/thorsten/medium/de_DE-thorsten-medium.onnx",
            name: "de_DE-thorsten-medium.onnx",
            sha256: "7e64762d8e5118bb578f2eea6207e1a35a8e0c30595010b666f983fc87bb7819",
            bytes: 63_201_294,
            archive: false,
        },
        File {
            url: "https://huggingface.co/rhasspy/piper-voices/resolve/v1.0.0/de/de_DE/thorsten/medium/de_DE-thorsten-medium.onnx.json",
            name: "de_DE-thorsten-medium.onnx.json",
            sha256: "974adee790533adb273a1ac88f49027d2a1b8f0f2cf4905954a4791e79264e85",
            bytes: 4_819,
            archive: false,
        },
    ]),
    // OHF voice datasets: CC0
    ("es", [
        File {
            url: "https://huggingface.co/rhasspy/piper-voices/resolve/v1.0.0/es/es_ES/davefx/medium/es_ES-davefx-medium.onnx",
            name: "es_ES-davefx-medium.onnx",
            sha256: "6658b03b1a6c316ee4c265a9896abc1393353c2d9e1bca7d66c2c442e222a917",
            bytes: 63_201_294,
            archive: false,
        },
        File {
            url: "https://huggingface.co/rhasspy/piper-voices/resolve/v1.0.0/es/es_ES/davefx/medium/es_ES-davefx-medium.onnx.json",
            name: "es_ES-davefx-medium.onnx.json",
            sha256: "0e0dda87c732f6f38771ff274a6380d9252f327dca77aa2963d5fbdf9ec54842",
            bytes: 4_817,
            archive: false,
        },
    ]),
    // SIWIS French Speech Synthesis Database: CC BY 4.0
    ("fr", [
        File {
            url: "https://huggingface.co/rhasspy/piper-voices/resolve/v1.0.0/fr/fr_FR/siwis/medium/fr_FR-siwis-medium.onnx",
            name: "fr_FR-siwis-medium.onnx",
            sha256: "641d1ab097da2b81128c076810edb052b385decc8be3381814802a64a73baf99",
            bytes: 63_201_294,
            archive: false,
        },
        File {
            url: "https://huggingface.co/rhasspy/piper-voices/resolve/v1.0.0/fr/fr_FR/siwis/medium/fr_FR-siwis-medium.onnx.json",
            name: "fr_FR-siwis-medium.onnx.json",
            sha256: "39479916c2db192b5ac9764daddd0c744d83e023ad890c6976c0633ae4df8959",
            bytes: 4_875,
            archive: false,
        },
    ]),
    // OHF voice datasets: CC0
    ("pl", [
        File {
            url: "https://huggingface.co/rhasspy/piper-voices/resolve/v1.0.0/pl/pl_PL/darkman/medium/pl_PL-darkman-medium.onnx",
            name: "pl_PL-darkman-medium.onnx",
            sha256: "db505438a5364e8e2e0242c4324130a873ed660dfbe8d9689cef428ffb1b645f",
            bytes: 63_201_294,
            archive: false,
        },
        File {
            url: "https://huggingface.co/rhasspy/piper-voices/resolve/v1.0.0/pl/pl_PL/darkman/medium/pl_PL-darkman-medium.onnx.json",
            name: "pl_PL-darkman-medium.onnx.json",
            sha256: "70f999f11fa8ad13d3ef779041ee93c9f38be5abdbacdfad42449712fe91c81b",
            bytes: 4_816,
            archive: false,
        },
    ]),
];

/// The languages there is a voice for on Linux; Windows and macOS have their own.
pub fn voices() -> impl Iterator<Item = &'static str> {
    VOICES.iter().map(|(language, _)| *language)
}

/// What a download is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    Hear(Model),
    /// The voice of a language in [`voices`].
    Speak(&'static str),
}

impl Need {
    fn files(self) -> Vec<&'static File> {
        match self {
            Self::Hear(model) => vec![&MODELS[model as usize]],
            Self::Speak(language) if cfg!(target_os = "linux") => {
                let voice = VOICES.iter().find(|(l, _)| *l == language).unwrap_or(&VOICES[0]);
                std::iter::once(&PIPER).chain(&voice.1).collect()
            }
            // Windows and macOS have voices of their own.
            Self::Speak(_) => Vec::new(),
        }
    }

    pub fn installed(self) -> bool {
        let files = self.files();
        files.is_empty() || dir().is_some_and(|dir| files.iter().all(|f| dir.join(f.name).exists()))
    }

    pub fn megabytes(self) -> u64 {
        self.files().iter().map(|f| f.bytes).sum::<u64>().div_ceil(1_000_000)
    }
}

fn dir() -> Option<PathBuf> {
    crate::voice_dir()
}

pub fn model(model: Model) -> Option<PathBuf> {
    dir().map(|d| d.join(MODELS[model as usize].name))
}

/// Piper's program and the voice of `language`.
pub fn piper(language: &str) -> Option<(PathBuf, PathBuf)> {
    let voice = VOICES.iter().find(|(l, _)| *l == language).unwrap_or(&VOICES[0]);
    dir().map(|d| (d.join(PIPER.name).join("piper"), d.join(voice.1[0].name)))
}

/// Fetches what `need` still lacks, telling `notice` how far it is. Blocks; one at a time, so two
/// that ask for the same thing fetch it once.
pub fn ensure(need: Need, notice: &dyn Fn(String), cancelled: &dyn Fn() -> bool) -> Result<(), String> {
    static ONE: Mutex<()> = Mutex::new(());
    if need.installed() {
        return Ok(());
    }
    let what = if matches!(need, Need::Hear(_)) { "speech model" } else { "voice" };
    notice(format!("Installing the {what}…"));
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = dir().ok_or("There is no folder to keep the speech files in")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Couldn’t create {}: {e}", dir.display()))?;
    let files: Vec<_> = need.files().into_iter().filter(|f| !dir.join(f.name).exists()).collect();
    let all = files.iter().map(|f| f.bytes).sum::<u64>().max(1);
    let (mut before, shown) = (0, Cell::new(0));
    for file in files {
        get(file, &dir, cancelled, &|have| {
            let percent = (before + have) * 100 / all;
            if percent != shown.replace(percent) {
                notice(format!("Installing the {what}… {percent}%"));
            }
        })?;
        before += file.bytes;
    }
    notice(String::new());
    Ok(())
}

fn get(file: &File, dir: &Path, cancelled: &dyn Fn() -> bool, progress: &dyn Fn(u64)) -> Result<(), String> {
    // Beside its place, so the finished file only has to be renamed.
    let work = tempfile::Builder::new().prefix(".fetch-").tempdir_in(dir).map_err(|e| e.to_string())?;
    let part = work.path().join("file");
    let mut curl = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    curl.args(["-sSfL", "--proto", "=https", "--proto-redir", "=https", "--connect-timeout", "20", "--speed-limit", "1000", "--speed-time", "60", "-o"])
        .arg(&part)
        .arg(file.url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    super::speak::hide_window(&mut curl);
    let mut child = curl.spawn().map_err(|_| "curl is needed to download the speech files")?;
    let status = loop {
        if cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Cancelled".into());
        }
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        let have = std::fs::metadata(&part).map_or(0, |m| m.len());
        progress(have.min(file.bytes));
        std::thread::sleep(Duration::from_millis(100));
    };
    if !status.success() {
        return Err("The download failed. Check the connection and try again".into());
    }
    if sha256(&part)? != file.sha256 {
        return Err("The downloaded file isn’t the expected one, so it was deleted".into());
    }
    let ready = if file.archive {
        let done = Command::new("tar").arg("-xzf").arg(&part).arg("-C").arg(work.path()).stdin(Stdio::null()).output();
        if !done.is_ok_and(|out| out.status.success()) {
            return Err("Couldn’t unpack the voice (tar)".into());
        }
        work.path().join(file.name)
    } else {
        part
    };
    std::fs::rename(ready, dir.join(file.name)).map_err(|e| format!("Couldn’t save the speech files: {e}"))
}

fn sha256(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut sum = digest::Context::new(&digest::SHA256);
    let mut chunk = vec![0; 1 << 16];
    loop {
        match std::io::Read::read(&mut file, &mut chunk).map_err(|e| e.to_string())? {
            0 => break,
            n => sum.update(&chunk[..n]),
        }
    }
    Ok(sum.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_a_file_by_its_sum() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a");
        std::fs::write(&path, "abc").unwrap();
        assert_eq!(sha256(&path).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        for need in Model::ALL.map(Need::Hear).into_iter().chain(voices().map(Need::Speak)) {
            assert!(need.files().iter().all(|f| f.url.starts_with("https://") && f.sha256.len() == 64));
        }
    }
}
