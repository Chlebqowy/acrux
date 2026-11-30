//! The native window: [`WindowConfig`] (part of the config file) and [`run`], which opens it
//! with eframe and drives the [`App`]. Everything is drawn inside this one window.

use serde::{Deserialize, Serialize};

use crate::app::App;
use crate::error::{AppError, ErrorKind, Result};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowConfig {
    pub title: String,
    /// Inner size in points.
    pub size: Option<[f32; 2]>,
    pub min_size: Option<[f32; 2]>,
    pub maximized: bool,
    pub fullscreen: bool,
    pub decorations: bool,
    pub resizable: bool,
    pub transparent: bool,
    pub always_on_top: bool,
    /// Window class / app id on X11 and Wayland (for window manager rules).
    pub app_id: Option<String>,
    pub vsync: bool,
    /// egui zoom factor (1.0 = the system scale).
    pub zoom: f32,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            title: crate::APP_TITLE.to_owned(),
            size: Some([960.0, 640.0]),
            min_size: Some([320.0, 200.0]),
            maximized: false,
            fullscreen: false,
            decorations: true,
            resizable: true,
            transparent: false,
            always_on_top: false,
            app_id: None,
            vsync: true,
            zoom: 1.0,
        }
    }
}

impl WindowConfig {
    pub fn native_options(&self) -> eframe::NativeOptions {
        let mut viewport = egui::ViewportBuilder::default()
            .with_title(self.title.clone())
            .with_maximized(self.maximized)
            .with_fullscreen(self.fullscreen)
            .with_decorations(self.decorations)
            .with_resizable(self.resizable)
            .with_transparent(self.transparent);
        if let Some(size) = self.size {
            viewport = viewport.with_inner_size(size);
        }
        if let Some(size) = self.min_size {
            viewport = viewport.with_min_inner_size(size);
        }
        if self.always_on_top {
            viewport = viewport.with_always_on_top();
        }
        if let Some(app_id) = &self.app_id {
            viewport = viewport.with_app_id(app_id.clone());
        }
        if let Ok(icon) = eframe::icon_data::from_png_bytes(crate::APP_ICON_PNG) {
            viewport = viewport.with_icon(std::sync::Arc::new(icon));
        }
        let mut options = eframe::NativeOptions { viewport, ..Default::default() };
        // eframe 0.37 keeps vsync in the renderer's options. With the `glow` renderer (see
        // Cargo.toml) set `options.glow_options.vsync = self.vsync` instead.
        options.wgpu_options.surface.present_mode = if self.vsync {
            eframe::wgpu::PresentMode::AutoVsync
        } else {
            eframe::wgpu::PresentMode::AutoNoVsync
        };
        options
    }
}

/// Open the window and run `app` until it quits.
pub fn run(app: App) -> Result<()> {
    let options = app.window.native_options();
    let title = app.window.title.clone();
    eframe::run_native(&title, options, Box::new(move |cc| Ok(Box::new(app.start(cc)))))
        .map_err(|error| AppError::from(error).kind(ErrorKind::Platform))
}
