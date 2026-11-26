//! Panic capture: panics become [`AppError`]s shown in the popup instead of killing the app.
//!
//! * [`install`] replaces the panic hook with one that records panics silently. `main.rs`
//!   calls it once at startup.
//! * [`catch`] runs a closure and turns a panic into `Err(AppError)` of kind
//!   [`ErrorKind::Panic`]. The app wraps every component hook in it.
//! * [`drain`] hands out panics nobody caught, e.g. from background threads. The app shows them
//!   in the popup on the next frame; `main.rs` prints what is left when the app exits.
//!
//! Requires `panic = "unwind"` (the default, pinned in `Cargo.toml`).

use std::any::Any;
use std::backtrace::{Backtrace, BacktraceStatus};
use std::fmt;
use std::panic::{self, AssertUnwindSafe, PanicHookInfo};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::{self, ThreadId};

use serde::{Deserialize, Serialize};

use super::{AppError, ErrorKind};

/// How many uncaught panics are kept before the oldest are dropped.
const MAX_QUEUED: usize = 64;

/// Panics recorded by the hook and not yet claimed by [`catch`] or [`drain`].
static RECORDED: Mutex<Vec<(ThreadId, PanicReport)>> = Mutex::new(Vec::new());

fn recorded() -> MutexGuard<'static, Vec<(ThreadId, PanicReport)>> {
    RECORDED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What is known about one panic.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PanicReport {
    pub message: String,
    /// `file:line:column` of the panic.
    pub location: Option<String>,
    pub thread: String,
    /// Captured when `RUST_BACKTRACE=1` (or `RUST_LIB_BACKTRACE=1`) is set.
    pub backtrace: Option<String>,
}

impl PanicReport {
    fn from_hook(info: &PanicHookInfo<'_>) -> Self {
        let backtrace = Backtrace::capture();
        PanicReport {
            message: payload_message(info.payload()),
            location: info.location().map(ToString::to_string),
            thread: current_thread_name(),
            backtrace: (backtrace.status() == BacktraceStatus::Captured)
                .then(|| backtrace.to_string()),
        }
    }
}

impl fmt::Display for PanicReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "thread '{}' panicked", self.thread)?;
        if let Some(location) = &self.location {
            write!(f, " at {location}")?;
        }
        write!(f, ":\n{}", self.message)?;
        if let Some(backtrace) = &self.backtrace {
            write!(f, "\n{backtrace}")?;
        }
        Ok(())
    }
}

impl From<PanicReport> for AppError {
    fn from(report: PanicReport) -> Self {
        AppError {
            kind: ErrorKind::Panic,
            message: format!("panic: {}", report.message),
            location: report.location,
            details: report.backtrace,
            ..AppError::default()
        }
    }
}

/// Install the recording panic hook (replaces any previous hook).
pub fn install() {
    panic::set_hook(Box::new(|info| {
        let report = PanicReport::from_hook(info);
        let mut queue = recorded();
        if queue.len() >= MAX_QUEUED {
            queue.remove(0);
        }
        queue.push((thread::current().id(), report));
    }));
}

/// Run `f`, converting a panic into an [`AppError`] of kind [`ErrorKind::Panic`].
///
/// Works with or without [`install`]; with it, the error also carries the location and an
/// optional backtrace.
pub fn catch<R>(f: impl FnOnce() -> R) -> Result<R, AppError> {
    panic::catch_unwind(AssertUnwindSafe(f)).map_err(|payload| {
        let me = thread::current().id();
        let mut queue = recorded();
        let report = match queue.iter().rposition(|(thread, _)| *thread == me) {
            Some(index) => queue.remove(index).1,
            None => PanicReport {
                message: payload_message(&*payload),
                thread: current_thread_name(),
                ..PanicReport::default()
            },
        };
        report.into()
    })
}

/// Take every recorded panic that no [`catch`] claimed (oldest first).
pub fn drain() -> Vec<PanicReport> {
    recorded().drain(..).map(|(_, report)| report).collect()
}

fn payload_message(payload: &(dyn Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "non-string panic payload".to_owned()
    }
}

fn current_thread_name() -> String {
    thread::current().name().unwrap_or("<unnamed>").to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catch_converts_panics() {
        let result: Result<(), AppError> = catch(|| panic!("kaboom"));
        let error = result.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Panic);
        assert!(error.message.contains("kaboom"));
        assert_eq!(catch(|| 7).unwrap(), 7);
    }
}
