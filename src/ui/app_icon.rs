//! The app icon in any agent's colours (Naron's "App icon" setting) or in flat Nord colours. The window icon changes at
//! once; on Linux the launcher's icon (the user's hicolor theme) is replaced too.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::orbit::backend::BackendKind;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppIcon {
    #[default]
    Default,
    Claude,
    Agy,
    Codex,
    Kimi,
    Local,
    Nord,
}

impl AppIcon {
    pub const ALL: [AppIcon; 7] = [Self::Default, Self::Claude, Self::Agy, Self::Codex, Self::Kimi, Self::Local, Self::Nord];

    /// The agent whose colours it has.
    pub fn backend(self) -> Option<BackendKind> {
        match self {
            Self::Default | Self::Nord => None,
            Self::Claude => Some(BackendKind::Claude),
            Self::Agy => Some(BackendKind::Agy),
            Self::Codex => Some(BackendKind::Codex),
            Self::Kimi => Some(BackendKind::Kimi),
            Self::Local => Some(BackendKind::Local),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Nord => "Nord",
            _ => self.backend().map_or("Acrux", BackendKind::label),
        }
    }

    /// Rendered by `cargo run --example icon`.
    pub fn png(self) -> &'static [u8] {
        match self {
            Self::Default => crate::APP_ICON_PNG,
            Self::Claude => include_bytes!("../../assets/icon/acrux-ai-claude.png"),
            Self::Agy => include_bytes!("../../assets/icon/acrux-ai-agy.png"),
            Self::Codex => include_bytes!("../../assets/icon/acrux-ai-codex.png"),
            Self::Kimi => include_bytes!("../../assets/icon/acrux-ai-kimi.png"),
            Self::Local => include_bytes!("../../assets/icon/acrux-ai-local.png"),
            Self::Nord => include_bytes!("../../assets/icon/acrux-ai-nord.png"),
        }
    }

    /// Shows this icon on the window and, on Linux, in the launcher.
    pub fn apply(self, ctx: &egui::Context) {
        if let Ok(icon) = eframe::icon_data::from_png_bytes(self.png()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(std::sync::Arc::new(icon))));
        }
        if cfg!(all(unix, not(target_os = "macos"), not(target_os = "android")))
            && let Some(data) = dirs::data_dir()
            && let Err(err) = self.write_launcher(&data)
        {
            eprintln!("Could not change the launcher icon: {err}");
        }
    }

    /// Writes the icon the desktop entry names into the user's data folder `data`. The default
    /// icon only replaces a file that is there, so it never shadows a system install's.
    fn write_launcher(self, data: &Path) -> std::io::Result<()> {
        let path: PathBuf = data.join("icons/hicolor/256x256/apps").join(format!("{}.png", crate::APP_ID));
        if self == Self::Default && !path.exists() {
            return Ok(());
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, self.png())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_decodes_and_differs() {
        for icon in AppIcon::ALL {
            assert!(eframe::icon_data::from_png_bytes(icon.png()).is_ok());
            assert_eq!(AppIcon::ALL.iter().filter(|other| other.png() == icon.png()).count(), 1);
        }
    }

    #[test]
    fn the_default_icon_does_not_create_a_launcher_override() {
        let data = std::env::temp_dir().join(format!("acrux-app-icon-{}", std::process::id()));
        let file = data.join("icons/hicolor/256x256/apps").join(format!("{}.png", crate::APP_ID));
        AppIcon::Default.write_launcher(&data).unwrap();
        assert!(!file.exists());
        AppIcon::Kimi.write_launcher(&data).unwrap();
        AppIcon::Default.write_launcher(&data).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), crate::APP_ICON_PNG);
        let _ = std::fs::remove_dir_all(&data);
    }
}
