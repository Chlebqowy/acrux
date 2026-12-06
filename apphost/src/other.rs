//! Platforms that can't host other apps' windows: nothing is found, nothing is embedded.

use crate::{Parent, Place, WindowId, WindowInfo};

pub struct Embedded(WindowId);

impl Embedded {
    pub fn id(&self) -> WindowId {
        self.0
    }
}

pub fn list() -> Vec<WindowInfo> {
    Vec::new()
}

pub fn processes() -> Vec<(u32, u32)> {
    Vec::new()
}

pub fn alive(_: &Embedded) -> bool {
    false
}

pub fn title(_: &Embedded) -> String {
    String::new()
}

pub fn embed(_: Parent, _: WindowId) -> Result<Embedded, String> {
    Err("This platform can't hold other apps' windows.".to_owned())
}

pub fn place(_: &mut Embedded, _: Parent, _: Option<Place>) {}

pub fn needs_place(_: &Embedded) -> bool {
    false
}

pub fn cursor_inside(_: &Embedded) -> bool {
    false
}

pub fn focus(_: &Embedded) {}

pub fn unfocus(_: Parent) {}

pub fn release(_: Embedded) {}

pub fn close(_: WindowId) {}
