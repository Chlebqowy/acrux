pub mod client;
pub mod kimi;
pub mod pool;
pub mod protocol;
pub(crate) mod transcript;

pub(crate) use client::log_payload;
pub use client::{AcpClient, AcpEvent, RawDirection, RawLogEntry};
pub use pool::AcpPool;
pub use protocol::{
    ModeOption, ModelOption, PermissionOption, PermissionRequest, PlanEntry, PlanStatus,
    SessionSummary, SlashCommandInfo, ToolCallKind, ToolCallStatus,
};
