//! The user's message: plain right-aligned text, no bubble.
//!
//! To add something to it (an attachment, a quote, an image): add a [`Part`] variant and its
//! arm in [`show`]. Parts stack top to bottom, each against the right edge.

use egui::{Align, Layout, Ui};

use super::super::style::{S1, Tokens};
use super::super::typography::{BODY, Ink};

/// Widest a message gets, as a share of the section.
const WIDTH: f32 = 0.88;

/// One block of a user message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part<'a> {
    Text(&'a str),
    /// A small line under the message (unsent, queued).
    Note(&'a str, Ink),
}

/// Draws the parts. The text is selectable.
pub fn show(ui: &mut Ui, parts: &[Part<'_>], t: &Tokens) {
    let width = ui.available_width();
    let max = (width * WIDTH).max(120.0);
    ui.allocate_ui_with_layout(egui::vec2(width, 0.0), Layout::top_down(Align::Max), |ui| {
        ui.spacing_mut().item_spacing.y = S1;
        for part in parts {
            let (text, ink) = match *part {
                Part::Text(text) => (text, Ink::Accent),
                Part::Note(text, ink) => (text, ink),
            };
            let mut job = BODY.job(text, t.ink(ink), max);
            job.halign = Align::Max;
            ui.add(egui::Label::new(job).wrap().selectable(true));
        }
    });
}
