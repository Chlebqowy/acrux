//! This computer's microphone, into a [`Session`].

use std::cell::Cell;
use std::sync::Arc;
use std::sync::mpsc::{Sender, TryRecvError, channel};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};

use super::assets;
use super::audio::{RATE, level, resample};
use super::hear::{Heard, Session};

/// An open microphone. Dropping it closes it and drops what was said.
pub struct Listening(Sender<()>);

impl Listening {
    /// Closes the microphone and keeps the text: [`Heard::Final`] follows.
    pub fn finish(self) {
        let _ = self.0.send(());
    }
}

/// Installs the model if it is missing, opens the microphone and reports to `on` from other threads. Opening can take a moment, so
/// failures arrive as [`Heard::Failed`] too.
pub fn listen(on: impl Fn(Heard) + Send + Sync + 'static) -> Result<Listening, String> {
    let on = Arc::new(on);
    if !super::hear::supported() {
        return Err("This computer’s processor is too old for speech recognition".into());
    }
    let (send, receive) = channel();
    // The stream lives on its own thread: on some systems it can't move between threads.
    std::thread::Builder::new()
        .name("acrux-mic".into())
        .spawn(move || {
            let config = super::config();
            // Finished or dropped before there was anything to hear.
            let gone = Cell::new(false);
            let cancelled = || {
                gone.set(gone.get() || !matches!(receive.try_recv(), Err(TryRecvError::Empty)));
                gone.get()
            };
            let ready = assets::ensure(assets::Need::Hear(config.model), &|text| on(Heard::Notice(text)), &cancelled);
            if cancelled() {
                return on(Heard::Final(String::new()));
            }
            let started = ready.and_then(|()| {
                let on = on.clone();
                Session::start(&config.language, move |heard| on(heard))
            });
            match started.and_then(|session| open(&session, &on).map(|stream| (session, stream))) {
                Ok((session, stream)) => {
                    on(Heard::Ready);
                    let keep = receive.recv().is_ok();
                    drop(stream);
                    if keep {
                        session.finish();
                    }
                }
                Err(why) => on(Heard::Failed(why)),
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(Listening(send))
}

fn open(session: &Session, on: &Arc<impl Fn(Heard) + Send + Sync + 'static>) -> Result<cpal::Stream, String> {
    let device = cpal::default_host().default_input_device().ok_or("No microphone was found")?;
    let config = device.default_input_config().map_err(|e| format!("Couldn’t open the microphone: {e}"))?;
    let stream = match config.sample_format() {
        SampleFormat::F32 => record::<f32>(&device, config, session, on),
        SampleFormat::I16 => record::<i16>(&device, config, session, on),
        SampleFormat::U16 => record::<u16>(&device, config, session, on),
        SampleFormat::I32 => record::<i32>(&device, config, session, on),
        SampleFormat::U8 => record::<u8>(&device, config, session, on),
        other => return Err(format!("The microphone’s {other} format isn’t supported")),
    }
    .map_err(|e| format!("Couldn’t open the microphone: {e}"))?;
    stream.play().map_err(|e| format!("Couldn’t open the microphone: {e}"))?;
    Ok(stream)
}

fn record<T: SizedSample>(
    device: &cpal::Device,
    config: cpal::SupportedStreamConfig,
    session: &Session,
    on: &Arc<impl Fn(Heard) + Send + Sync + 'static>,
) -> Result<cpal::Stream, cpal::Error>
where
    f32: FromSample<T>,
{
    let (channels, rate) = (usize::from(config.channels()).max(1), config.sample_rate());
    let (session, on, failed) = (session.clone(), on.clone(), on.clone());
    // Handed on every 25 ms, whatever the device's own buffer is.
    let step = rate as usize / 40;
    let mut waiting: Vec<f32> = Vec::with_capacity(step * 2);
    device.build_input_stream(
        config.into(),
        move |data: &[T], _: &_| {
            waiting.extend(data.chunks_exact(channels).map(|frame| frame.iter().map(|s| f32::from_sample(*s)).sum::<f32>() / channels as f32));
            if waiting.len() >= step {
                on(Heard::Level(level(&waiting)));
                session.push(resample(&waiting, rate, RATE));
                waiting.clear();
            }
        },
        move |error: cpal::Error| {
            if !matches!(error.kind(), cpal::ErrorKind::Xrun | cpal::ErrorKind::RealtimeDenied | cpal::ErrorKind::DeviceChanged) {
                failed(Heard::Failed(format!("The microphone stopped: {error}")));
            }
        },
        None,
    )
}
