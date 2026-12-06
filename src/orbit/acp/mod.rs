pub mod client;
pub mod pool;
pub mod protocol;
pub(crate) mod transcript;

pub use client::{AcpClient, AcpEvent, RawDirection, RawLogEntry};
pub use pool::AcpPool;
pub use protocol::{
    ModeOption, ModelOption, PermissionOption, PermissionRequest, PlanEntry, PlanStatus,
    SessionSummary, SlashCommandInfo, ToolCallKind, ToolCallStatus,
};
