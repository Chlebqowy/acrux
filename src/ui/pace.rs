//! How often animations redraw the window, and what a computer without a real GPU gets.
//!
//! egui redraws the whole window for every frame, so an 8 px pulsing dot costs as much as a
//! scroll. [`next_frame`] spaces those frames by what draws them ([`Gpu`]), by the effects mode
//! and by whether anybody is looking. Input, scrolling and popups never go through here: they
//! always redraw at once.

use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use eframe::wgpu::{AdapterInfo, DeviceType};
use egui::Context;

use super::fx::{Effects, Fx};

/// What draws the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Gpu {
    /// A graphics card, or unknown (headless runs, before the window opens).
    Dedicated,
    /// Shares the processor's memory and power budget.
    Integrated,
    /// None: the processor draws every pixel (virtual machines, missing drivers, old hardware).
    Software,
}

static GPU: AtomicU8 = AtomicU8::new(Gpu::Dedicated as u8);

impl Gpu {
    pub fn of(info: &AdapterInfo) -> Self {
        let name = info.name.to_lowercase();
        let software = ["llvmpipe", "softpipe", "swiftshader", "basic render"];
        match info.device_type {
            DeviceType::Cpu => Self::Software,
            _ if software.iter().any(|s| name.contains(s)) => Self::Software,
            DeviceType::IntegratedGpu | DeviceType::VirtualGpu => Self::Integrated,
            DeviceType::DiscreteGpu | DeviceType::Other => Self::Dedicated,
        }
    }

    pub fn current() -> Self {
        match GPU.load(Ordering::Relaxed) {
            1 => Self::Integrated,
            2 => Self::Software,
            _ => Self::Dedicated,
        }
    }

    /// Called once, when the window opens (not by headless runs, whose pictures must not depend
    /// on the computer).
    pub fn remember(self) {
        GPU.store(self as u8, Ordering::Relaxed);
    }
}

/// Whether the processor draws the window.
pub fn software() -> bool {
    Gpu::current() == Gpu::Software
}

/// Time between frames of a running animation; `None` is the display's own rate.
fn interval(gpu: Gpu, effects: Effects, focused: bool) -> Option<Duration> {
    let ms = match (gpu, focused) {
        // Somebody chose these effects in spite of the cost.
        (Gpu::Software, true) if effects == Effects::Full => 100,
        (Gpu::Software, true) => 250,
        (Gpu::Software, false) => 500,
        (_, false) => 66,
        (Gpu::Integrated, true) => 33,
        // Only status dots and spinners move here.
        (Gpu::Dedicated, true) if effects != Effects::Full => 33,
        (Gpu::Dedicated, true) => return None,
    };
    Some(Duration::from_millis(ms))
}

/// Asks for the next frame of an ongoing animation. A minimised window asks for none (it
/// resumes by itself when restored).
#[track_caller]
pub fn next_frame(ctx: &Context) {
    let (minimized, focused) = ctx.input(|i| (i.viewport().minimized == Some(true), i.focused));
    if minimized {
        return;
    }
    match interval(Gpu::current(), Fx::mode(ctx), focused) {
        Some(wait) => ctx.request_repaint_after(wait),
        None => ctx.request_repaint(),
    }
}

/// Redraws for news from an agent (a piece of its answer, a tool step). Without a GPU these are
/// gathered into a few frames a second, so drawing leaves the processor to the agent.
#[track_caller]
pub fn news(ctx: &Context) {
    if software() {
        ctx.request_repaint_after(Duration::from_millis(80));
    } else {
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weaker_hardware_never_draws_more_often() {
        for effects in [Effects::Full, Effects::Fast, Effects::None] {
            for focused in [true, false] {
                let [card, shared, none] = [Gpu::Dedicated, Gpu::Integrated, Gpu::Software]
                    .map(|gpu| interval(gpu, effects, focused).unwrap_or_default());
                assert!(card <= shared && shared < none);
            }
            assert!(interval(Gpu::Dedicated, effects, true) < interval(Gpu::Dedicated, effects, false));
        }
        assert_eq!(interval(Gpu::Dedicated, Effects::Full, true), None);
    }
}
