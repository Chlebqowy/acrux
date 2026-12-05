//! Meissa's icon on the home screen, drawn with `ratatui-image`: sixel, kitty or iTerm2 graphics
//! where the terminal has them, unicode half blocks elsewhere (and in screenshots).
//!
//! The renderers are plain functions of `AppState`, so the picker and the encoded image live in
//! a thread-local; each size is encoded once.

use std::cell::RefCell;

use image::DynamicImage;
use ratatui::Frame;
use ratatui::layout::{Rect, Size};
use ratatui_image::picker::{Picker, ProtocolType};
use ratatui_image::protocol::Protocol;
use ratatui_image::{Image, Resize};

/// `assets/meissa.png`, rendered by `cargo run --example icon -- --meissa` in the Acrux crate.
pub const ICON_PNG: &[u8] = include_bytes!("../assets/meissa.png");

struct Icon {
    picker: Picker,
    image: DynamicImage,
    /// Encoded images by size (the home screen's large icon and the inspector's small one).
    cached: Vec<(Size, Protocol)>,
}

thread_local! {
    static ICON: RefCell<Option<Icon>> = const { RefCell::new(None) };
}

/// Pick the graphics protocol. Call once after entering the alternate screen and before reading
/// terminal events (the query reads the terminal's reply from stdin). `MEISSA_IMAGES=halfblocks`
/// (or `sixel`, `kitty`, `iterm2`) overrides the detection.
pub fn init(query: bool) {
    let mut picker = if query { Picker::from_query_stdio().unwrap_or_else(|_| Picker::halfblocks()) } else { Picker::halfblocks() };
    if let Ok(name) = std::env::var("MEISSA_IMAGES") {
        let proto = match name.to_ascii_lowercase().as_str() {
            "sixel" => Some(ProtocolType::Sixel),
            "kitty" => Some(ProtocolType::Kitty),
            "iterm2" => Some(ProtocolType::Iterm2),
            "halfblocks" | "none" => Some(ProtocolType::Halfblocks),
            _ => None,
        };
        if let Some(p) = proto {
            picker.set_protocol_type(p);
        }
    }
    let Ok(image) = image::load_from_memory(ICON_PNG) else { return };
    ICON.with(|icon| *icon.borrow_mut() = Some(Icon { picker, image, cached: Vec::new() }));
}

/// The icon's size in cells for a square of `rows` text rows (cells are about twice as tall as
/// they are wide, so it is `2 * rows` columns wide).
pub fn size_for(rows: u16) -> Size {
    Size::new(rows * 2, rows)
}

/// Draws the icon centred in `area`; nothing when [`init`] wasn't called.
pub fn draw(frame: &mut Frame, area: Rect) {
    ICON.with(|icon| {
        let mut icon = icon.borrow_mut();
        let Some(icon) = icon.as_mut() else { return };
        let want = Size::new(area.width, area.height);
        if !icon.cached.iter().any(|(size, _)| *size == want) {
            let Ok(proto) = icon.picker.new_protocol(icon.image.clone(), want, Resize::Fit(None)) else { return };
            if icon.cached.len() >= 4 {
                icon.cached.remove(0);
            }
            icon.cached.push((want, proto));
        }
        if let Some((_, proto)) = icon.cached.iter().find(|(size, _)| *size == want) {
            let got = proto.size();
            let x = area.x + area.width.saturating_sub(got.width) / 2;
            let y = area.y + area.height.saturating_sub(got.height) / 2;
            frame.render_widget(Image::new(proto), Rect::new(x, y, got.width.min(area.width), got.height.min(area.height)));
        }
    });
}
