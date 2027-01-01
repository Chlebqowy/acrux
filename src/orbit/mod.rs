//! Orbit Deck's engine, lifted from `~/Projects/agytui` (Orbit Deck will stop being maintained
//! once Acrux is done, so this is a copy, not a shared crate). Everything here is UI-agnostic:
//! `core` runs one agent tab on tokio and publishes snapshots to the egui UI.

pub mod config_host;
pub mod acp;
pub mod agents;
pub(crate) mod auth;
pub mod backend;
pub mod checkpoint;
pub mod claude_models_api;
pub mod claude_rc;
pub mod cloud;
pub mod companion;
pub mod config;
pub mod core;
pub mod credit;
pub mod demo;
pub mod direct_api;
pub(crate) mod direct_chat;
pub mod direct_usage;
pub mod direct_settings;
pub mod engine;
pub mod forge;
pub mod git;
mod history;
pub mod images;
pub mod local_coder;
mod message_breaks;
pub mod modes;
pub mod news;
pub mod recap;
pub mod notify;
pub mod question;
pub mod remote;
pub mod runtime_env;
pub mod session_meta;
pub(crate) mod session_journal;
mod session_store;
pub mod session_usage;
pub mod shell_run;
pub mod skills;
pub mod state;
pub mod sync;
pub mod theme;
pub mod title;
pub mod tls;
pub mod usage;
pub mod visibility;
