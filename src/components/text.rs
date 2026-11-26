//! [`TextPanel`]: a general-purpose text component (static text, logs, status lines).

use egui::{Align, Label, Layout, TextWrapMode, Ui};
use serde::{Deserialize, Serialize};

use super::{Component, ComponentCx, MeasureCx};
use crate::error::Result;
use crate::layout::{HAlign, Measure};
use crate::name::Name;
use crate::theme::keys;

/// Text in one theme style. Measures itself exactly, so `Auto` sizes cost no extra pass.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextPanel {
    pub text: String,
    /// Theme key of the text.
    pub style: Name,
    pub wrap: bool,
    /// With `wrap` off: cut lines that don't fit with "…" (full text on hover) instead of
    /// letting them run past the box.
    pub truncate: bool,
    pub align: HAlign,
    /// Let the user select and copy the text.
    pub selectable: bool,
    pub can_focus: bool,
}

impl Default for TextPanel {
    fn default() -> Self {
        Self {
            text: String::new(),
            style: keys::TEXT,
            wrap: true,
            truncate: false,
            align: HAlign::Left,
            selectable: true,
            can_focus: false,
        }
    }
}

impl TextPanel {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }

    pub fn style(mut self, key: impl Into<Name>) -> Self {
        self.style = key.into();
        self
    }

    pub fn wrap(mut self, wrap: bool) -> Self {
        self.wrap = wrap;
        self
    }

    pub fn truncate(mut self, truncate: bool) -> Self {
        self.truncate = truncate;
        self
    }

    pub fn align(mut self, align: HAlign) -> Self {
        self.align = align;
        self
    }

    pub fn selectable(mut self, selectable: bool) -> Self {
        self.selectable = selectable;
        self
    }

    pub fn can_focus(mut self, can_focus: bool) -> Self {
        self.can_focus = can_focus;
        self
    }

    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
    }
}

impl Component for TextPanel {
    fn ui(&mut self, ui: &mut Ui, cx: &mut ComponentCx<'_>) -> Result<()> {
        let rich = cx.style(self.style).rich(self.text.as_str(), ui.style());
        let align = match self.align {
            HAlign::Left => Align::LEFT,
            HAlign::Center => Align::Center,
            HAlign::Right => Align::RIGHT,
        };
        let wrap = match (self.wrap, self.truncate) {
            (true, _) => TextWrapMode::Wrap,
            (false, true) => TextWrapMode::Truncate,
            (false, false) => TextWrapMode::Extend,
        };
        ui.with_layout(Layout::top_down(align), |ui| {
            ui.add(Label::new(rich).wrap_mode(wrap).selectable(self.selectable));
        });
        Ok(())
    }

    fn measure(&self, request: Measure, cx: &MeasureCx<'_>) -> Option<f32> {
        let font = cx.theme.get(self.style).font(cx.style);
        let size = match request {
            Measure::Width { .. } => cx.text_size(&self.text, font, f32::INFINITY),
            Measure::Height { width } => {
                cx.text_size(&self.text, font, if self.wrap { width } else { f32::INFINITY })
            }
        };
        Some(request.of(size))
    }

    fn focusable(&self) -> bool {
        self.can_focus
    }
}
