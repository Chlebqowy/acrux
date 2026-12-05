//! The Android preview of Acrux: the real app (`acrux::setup`) with canned demo tabs, to look at
//! its UI on a phone. The phone's screen stands in for a monitor: its short side is
//! `SHORT_SIDE` points whatever its pixel density, so landscape is a wide monitor and the
//! portrait APK a vertical one. Pinch to make the "monitor" bigger or smaller.
#![cfg(target_os = "android")]

use acrux::app::App;
use acrux::error::panic;
use acrux::palette::UserPalette;
use acrux::{setup, ui::Shell};
use winit::platform::android::activity::AndroidApp;

/// Points along the screen's short side at start.
const SHORT_SIDE: f32 = 720.0;
/// How far pinching goes.
const SHORT_RANGE: std::ops::RangeInclusive<f32> = 360.0..=1440.0;

struct Preview {
    app: App,
    short_side: f32,
}

impl eframe::App for Preview {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let pinch = ctx.input(|input| input.zoom_delta());
        self.short_side = (self.short_side / pinch).clamp(*SHORT_RANGE.start(), *SHORT_RANGE.end());
        let rect = ctx.content_rect();
        let pixels = rect.width().min(rect.height()) * ctx.pixels_per_point();
        let native = ctx.native_pixels_per_point().unwrap_or(1.0);
        let zoom = pixels / (self.short_side * native);
        if zoom > 0.0 && (zoom - ctx.zoom_factor()).abs() > 0.005 {
            ctx.set_zoom_factor(zoom);
        }
        eframe::App::ui(&mut self.app, ui, frame);
    }
}

// SAFETY: the one `android_main` symbol of this library, which android-activity calls.
#[unsafe(no_mangle)]
fn android_main(android: AndroidApp) {
    if let Some(dir) = android.internal_data_path() {
        // SAFETY: nothing else runs yet, so no thread reads the environment meanwhile.
        unsafe {
            // The preview stores its data in its Android app sandbox.
            std::env::set_var("HOME", &dir);
            std::env::set_var("ACRUX_PRIVATE_FILES", dir);
            // The demo has a phone linked, which shifts the hue; show the normal colours.
            std::env::set_var("ACRUX_DEMO_LINKED", "0");
        }
    }
    panic::install();

    let mut config = setup::config();
    let (palette, palette_error) = UserPalette::load_user(acrux::APP_ID);
    config.theme = palette.under(&config.theme);
    let shell = Shell::with_demo(Some("populated".to_owned()));
    let mut app = setup::build_with(config, shell).with_visuals(palette.visuals());
    if let Some(error) = palette_error {
        app.report(error);
    }

    let mut options = app.window.native_options();
    options.android_app = Some(android);
    let result = eframe::run_native(
        acrux::APP_TITLE,
        options,
        Box::new(move |cc| Ok(Box::new(Preview { app: app.start(cc), short_side: SHORT_SIDE }))),
    );
    if let Err(error) = result {
        eprintln!("error: {error}");
    }
}
