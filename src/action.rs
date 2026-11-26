//! [`Action`]: the messages that change app state.
//!
//! Actions come from key bindings, from components (`cx.emit`), from the error popup and from
//! background threads (`EventSender::action`). They are applied after the frame's drawing: the
//! app handles the built-in ones, runs the action hooks, then passes every action to
//! components' `on_action` (all of them, or only `target` for `Custom`).
//!
//! Add your own variants here for typed messages, or use [`Action::Custom`] for names that
//! only exist in config files.

use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::name::Name;
use crate::params::{Params, Value};
use crate::theme::ThemeMode;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Action {
    /// Close the window (ends the app).
    Quit,
    /// Draw another frame even without input.
    Redraw,
    /// Move focus to the next / previous focusable component (in layout order).
    FocusNext,
    FocusPrev,
    /// Focus a specific component.
    Focus(Name),
    /// Switch to another named layout from `App::layouts`.
    SetLayout(Name),
    /// Show / hide / toggle the layout node named this (its `id`, or a leaf's component) in
    /// the current layout.
    Show(Name),
    Hide(Name),
    Toggle(Name),
    /// Switch egui's base visuals.
    SetThemeMode(ThemeMode),
    /// Toggle the layout debug overlay.
    ToggleDebug,
    /// Add an error to the log (and show it, depending on its severity).
    ShowError(AppError),
    /// Dismiss the newest / every pending error shown by the popup.
    DismissError,
    DismissAllErrors,
    /// Several actions in order (bind one key to all of them).
    Batch(Vec<Action>),
    /// A named action with data. Delivered only to `target` when set, otherwise to every
    /// component.
    Custom {
        name: Name,
        #[serde(default)]
        target: Option<Name>,
        #[serde(default)]
        params: Params,
    },
}

impl Action {
    /// A `Custom` action for every component.
    pub fn custom(name: impl Into<Name>) -> Self {
        Action::Custom { name: name.into(), target: None, params: Params::default() }
    }

    /// Restrict a `Custom` action to one component (no effect on other variants).
    pub fn to(mut self, component: impl Into<Name>) -> Self {
        if let Action::Custom { target, .. } = &mut self {
            *target = Some(component.into());
        }
        self
    }

    /// Add a parameter to a `Custom` action (no effect on other variants).
    pub fn param(mut self, key: impl Into<Name>, value: impl Into<Value>) -> Self {
        if let Action::Custom { params, .. } = &mut self {
            params.set(key, value);
        }
        self
    }

    /// The name of a `Custom` action.
    pub fn custom_name(&self) -> Option<Name> {
        match self {
            Action::Custom { name, .. } => Some(*name),
            _ => None,
        }
    }

    /// Whether this is the `Custom` action called `name`.
    pub fn is_custom(&self, name: &str) -> bool {
        self.custom_name().is_some_and(|id| id == name)
    }
}
