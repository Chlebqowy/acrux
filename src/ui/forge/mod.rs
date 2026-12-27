//! The Issues and Pull requests modes of the Git tab, for GitHub and GitLab.
//!
//! `api.rs` knows the two servers, `state.rs` what is loaded, `prompts.rs` what the agent is asked,
//! `view.rs` and `detail.rs` draw it. Those files and `demo.rs` are the same in Naron and Acrux;
//! `kit.rs` (each app's own look and diff editor) and `glue.rs` (each app's requests and chats) are not.
//!
//! The requests run on the host through the official `gh` and `glab` CLIs (both MIT).

pub mod api;
pub mod demo;
mod detail;
pub(crate) mod glue;
pub(crate) mod kit;
mod prompts;
pub mod state;
pub(crate) mod view;

pub use state::{Forge, View};
