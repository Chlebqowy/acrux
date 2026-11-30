//! Acrux's right sidebar: the inspector of Orbit Deck (`agytui/src/ui/mod.rs`, the right
//! column). For now it is only its panel: the same glass as the left sidebar, mirrored so the
//! ramp edge faces the body. Its contents come later.

use egui::Ui;

use super::Shell;
use super::widgets::{Edge, glass_panel};
use crate::prelude::*;

/// Width of the docked panel (the same as the expanded left sidebar).
pub const WIDTH: f32 = super::sidebar::WIDTH;
/// Narrower windows drop the inspector so the body keeps room (Deck hides it under 122 cells).
pub const MIN_WINDOW: f32 = 1100.0;

/// The inspector component: a handle to Acrux's shared state.
pub struct Inspector {
    pub shell: Shell,
}

impl Component for Inspector {
    fn ui(&mut self, ui: &mut Ui, _cx: &mut ComponentCx<'_>) -> Result<()> {
        let rect = ui.max_rect();
        let ctx = ui.ctx().clone();
        self.shell.with(&ctx, |acrux| glass_panel(ui, rect, &acrux.tokens, Edge::Left, 0.55));
        Ok(())
    }
}
