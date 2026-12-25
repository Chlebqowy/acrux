//! Samples: 16 kHz mono for whisper, WAV files from the voices, and playing them.

/// What whisper takes.
pub const RATE: u32 = 16_000;

/// `samples` at another rate. Going down averages, which is enough of a filter for speech.
pub fn resample(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || samples.is_empty() {
        return samples.to_vec();
    }
    let step = f64::from(from) / f64::from(to);
    let count = (samples.len() as f64 / step) as usize;
    (0..count)
        .map(|i| {
            let at = i as f64 * step;
            if step > 1.0 {
                let (a, b) = (at as usize, ((at + step) as usize).min(samples.len()));
                let part = &samples[a..b.max(a + 1)];
                part.iter().sum::<f32>() / part.len() as f32
            } else {
                let (a, t) = (at as usize, at.fract() as f32);
                let next = samples.get(a + 1).copied().unwrap_or(samples[a]);
                samples[a] + (next - samples[a]) * t
            }
        })
        .collect()
}

pub fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32).sqrt()
}

/// Loudness for the wave on screen: 0 for a quiet room, 1 for a loud voice.
pub fn level(samples: &[f32]) -> f32 {
    ((20.0 * rms(samples).max(1e-6).log10() + 50.0) / 38.0).clamp(0.0, 1.0)
}

/// Little-endian 16-bit samples, as a phone sends them.
pub fn from_pcm16(bytes: &[u8]) -> Vec<f32> {
    bytes.as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0).collect()
}

pub fn to_pcm16(samples: &[f32]) -> Vec<u8> {
    samples.iter().flat_map(|s| ((s * 32767.0).clamp(-32768.0, 32767.0) as i16).to_le_bytes()).collect()
}

/// The first channel and the rate of a 16-bit PCM WAV file.
pub fn read_wav(bytes: &[u8]) -> Option<(Vec<f32>, u32)> {
    let word = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let long = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    if bytes.get(..4)? != b"RIFF" || bytes.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut at, mut format) = (12, None);
    loop {
        let (name, size) = (bytes.get(at..at + 4)?, long(at + 4)? as usize);
        let body = at + 8;
        if name == b"fmt " {
            (word(body + 14)? == 16).then_some(())?;
            format = Some((usize::from(word(body + 2)?).max(1), long(body + 4)?));
        } else if name == b"data" {
            let (channels, rate) = format?;
            // A file written to a pipe has no real size.
            let data = &bytes[body.min(bytes.len())..body.saturating_add(size).min(bytes.len())];
            return Some((from_pcm16(data).into_iter().step_by(channels).collect(), rate));
        }
        at = body.checked_add(size)?.checked_add(size % 2)?;
    }
}

/// Plays `samples` on the default output and returns when they are over or `stop` says so.
#[cfg(all(feature = "dictation", not(target_os = "android")))]
pub fn play(samples: &[f32], rate: u32, stop: impl Fn() -> bool) -> Result<(), String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    let device = cpal::default_host().default_output_device().ok_or("There is no loudspeaker")?;
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let samples = resample(samples, rate, config.sample_rate());
    let count = samples.len();
    let (at, broken) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
    let stream = {
        let (at, broken, channels) = (at.clone(), broken.clone(), usize::from(config.channels()).max(1));
        let mut config: cpal::StreamConfig = config.into();
        config.buffer_size = cpal::BufferSize::Default;
        device.build_output_stream(
            config,
            move |out: &mut [f32], _: &_| {
                let from = at.load(Ordering::Relaxed);
                for (i, frame) in out.chunks_mut(channels).enumerate() {
                    frame.fill(samples.get(from + i).copied().unwrap_or(0.0));
                }
                at.store(from + out.len() / channels, Ordering::Relaxed);
            },
            move |error: cpal::Error| {
                if !matches!(error.kind(), cpal::ErrorKind::Xrun | cpal::ErrorKind::RealtimeDenied | cpal::ErrorKind::DeviceChanged) {
                    broken.store(true, Ordering::Relaxed);
                }
            },
            None,
        )
    }
    .map_err(|e| format!("Couldn’t open the loudspeaker: {e}"))?;
    stream.play().map_err(|e| e.to_string())?;
    // The buffer after the last sample still has to be heard.
    let mut tail = 6;
    while tail > 0 && !stop() && !broken.load(Ordering::Relaxed) {
        std::thread::sleep(std::time::Duration::from_millis(25));
        if at.load(Ordering::Relaxed) >= count {
            tail -= 1;
        }
    }
    if broken.load(Ordering::Relaxed) { Err("The loudspeaker stopped working".into()) } else { Ok(()) }
}

#[cfg(not(all(feature = "dictation", not(target_os = "android"))))]
pub fn play(_samples: &[f32], _rate: u32, _stop: impl Fn() -> bool) -> Result<(), String> {
    Err("This build of Acrux has no sound".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampling_keeps_length_and_level() {
        let tone: Vec<f32> = (0..48_000).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5).collect();
        for to in [16_000, 44_100, 96_000] {
            let out = resample(&tone, 48_000, to);
            assert!(out.len().abs_diff(to as usize) <= 1, "{to}: {}", out.len());
            assert!((rms(&out) - rms(&tone)).abs() < 0.01, "{to}");
        }
        assert!(level(&[0.0; 100]) == 0.0 && level(&tone) > 0.9);
    }

    #[test]
    fn reads_wav_files_and_refuses_broken_ones() {
        let mut wav = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0".to_vec();
        wav.extend(22_050u32.to_le_bytes());
        wav.extend([0; 4]);
        wav.extend([4, 0, 16, 0]);
        wav.extend(b"LIST\x03\0\0\0abc\0data\xff\xff\xff\xff");
        for v in [16384i16, 1, -16384, 1] {
            wav.extend(v.to_le_bytes());
        }
        assert_eq!(read_wav(&wav), Some((vec![0.5, -0.5], 22_050)));
        for cut in 0..wav.len() {
            let _ = read_wav(&wav[..cut]);
        }
        assert_eq!(read_wav(b"nope"), None);
    }
}
