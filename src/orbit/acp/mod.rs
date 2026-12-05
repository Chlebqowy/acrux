pub mod client;
pub mod protocol;
pub(crate) mod transcript;

pub use client::{AcpClient, AcpEvent, RawDirection, RawLogEntry};
pub use protocol::{
    ModeOption, ModelOption, PermissionOption, PermissionRequest, PlanEntry, PlanStatus,
    SessionSummary, SlashCommandInfo, ToolCallKind, ToolCallStatus,
};
