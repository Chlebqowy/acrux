//! Errors: one plain-data error type, a deduplicating log, panic capture and the popup.
//!
//! Everything that can go wrong ends up as an [`AppError`]: `Err` values returned from
//! component hooks, panics inside components (see [`mod@panic`]), layout problems, errors sent by
//! background threads, and anything you push yourself with [`crate::app::App::report`].
//! The app stores them in an [`ErrorLog`]; the [`popup`] module shows the ones that need
//! attention.
//!
//! [`AppError`] is deliberately data, not a trait object: it is `Clone` and serde-friendly, and
//! any `std::error::Error` converts into it with `?` (its source chain is captured as text).

pub mod panic;
pub mod popup;

use std::fmt;
use std::panic::Location;

use serde::{Deserialize, Serialize};

use crate::name::Name;

/// `Result` with [`AppError`] as the default error.
pub type Result<T, E = AppError> = std::result::Result<T, E>;

/// Broad category of an error. Add variants freely; nothing matches on them exhaustively.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ErrorKind {
    Io,
    /// Window, graphics or platform integration.
    Platform,
    Config,
    Layout,
    Render,
    Component,
    Panic,
    Task,
    #[default]
    Other,
}

/// How bad it is. Ordered: `Info < Warning < Error < Fatal`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum Severity {
    Info,
    Warning,
    #[default]
    Error,
    /// The app quits after this is dismissed (see `AppSettings::quit_on_fatal`).
    Fatal,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Severity::Info => "Info",
            Severity::Warning => "Warning",
            Severity::Error => "Error",
            Severity::Fatal => "Fatal error",
        })
    }
}

/// The error type used everywhere in the template.
///
/// Build one with [`AppError::msg`] / [`AppError::new`], or convert any `std::error::Error`
/// with `?`. Chain setters to add detail:
///
/// ```
/// use acrux::error::{AppError, ErrorKind, Severity};
/// let err = AppError::msg("could not load file").kind(ErrorKind::Io).warning().origin("files").here();
/// assert_eq!(err.severity, Severity::Warning);
/// assert_eq!(err.kind, ErrorKind::Io);
/// assert!(err.location.is_some());
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AppError {
    pub kind: ErrorKind,
    pub severity: Severity,
    /// The headline shown to the user.
    pub message: String,
    /// Underlying causes, outermost first (the `source()` chain of a converted error).
    pub causes: Vec<String>,
    /// Which component or subsystem reported it.
    pub origin: Option<Name>,
    /// Source location (`file:line:column`), if known.
    pub location: Option<String>,
    /// Free-form extra text, e.g. a backtrace.
    pub details: Option<String>,
}

impl AppError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into(), ..Self::default() }
    }

    /// An error of kind [`ErrorKind::Other`].
    pub fn msg(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Other, message)
    }

    pub fn kind(mut self, kind: ErrorKind) -> Self {
        self.kind = kind;
        self
    }

    pub fn severity(mut self, severity: Severity) -> Self {
        self.severity = severity;
        self
    }

    pub fn info(self) -> Self {
        self.severity(Severity::Info)
    }

    pub fn warning(self) -> Self {
        self.severity(Severity::Warning)
    }

    pub fn fatal(self) -> Self {
        self.severity(Severity::Fatal)
    }

    /// Set the origin unless one is already set.
    pub fn origin(mut self, origin: impl Into<Name>) -> Self {
        if self.origin.is_none() {
            self.origin = Some(origin.into());
        }
        self
    }

    pub fn cause(mut self, cause: impl Into<String>) -> Self {
        self.causes.push(cause.into());
        self
    }

    pub fn details(mut self, details: impl Into<String>) -> Self {
        self.details = Some(details.into());
        self
    }

    pub fn location(mut self, location: impl Into<String>) -> Self {
        self.location = Some(location.into());
        self
    }

    /// Record the caller's source location.
    #[track_caller]
    pub fn here(self) -> Self {
        self.location(Location::caller().to_string())
    }

    /// Wrap with a new headline; the old message becomes the first cause.
    pub fn context(mut self, message: impl Into<String>) -> Self {
        let previous = std::mem::replace(&mut self.message, message.into());
        self.causes.insert(0, previous);
        self
    }

    /// Whether two errors are "the same problem" (used to collapse repeats in the log).
    pub fn same_as(&self, other: &AppError) -> bool {
        self.kind == other.kind
            && self.severity == other.severity
            && self.message == other.message
            && self.origin == other.origin
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)?;
        if let Some(origin) = self.origin {
            write!(f, " [{origin}]")?;
        }
        for cause in &self.causes {
            write!(f, "\n  caused by: {cause}")?;
        }
        if let Some(location) = &self.location {
            write!(f, "\n  at {location}")?;
        }
        if let Some(details) = &self.details {
            write!(f, "\n{details}")?;
        }
        Ok(())
    }
}

/// Any standard error converts into an `AppError`, keeping its `source()` chain as text.
///
/// (Because of this blanket impl, `AppError` itself does not implement `std::error::Error`,
/// the same trade-off `anyhow::Error` makes.)
impl<E: std::error::Error> From<E> for AppError {
    fn from(error: E) -> Self {
        let mut causes = Vec::new();
        let mut source = error.source();
        while let Some(cause) = source {
            causes.push(cause.to_string());
            source = cause.source();
        }
        AppError { message: error.to_string(), causes, ..AppError::default() }
    }
}

/// `.context("...")` and friends on any `Result` whose error converts into [`AppError`].
/// (Named `ResultExt` so it doesn't clash with `egui::Context`.)
pub trait ResultExt<T> {
    /// Wrap the error with a new headline.
    fn context(self, message: impl Into<String>) -> Result<T>;
    /// Wrap the error with a lazily built headline.
    fn with_context<M: Into<String>>(self, message: impl FnOnce() -> M) -> Result<T>;
    /// Set the error kind.
    fn kind(self, kind: ErrorKind) -> Result<T>;
}

impl<T, E: Into<AppError>> ResultExt<T> for std::result::Result<T, E> {
    fn context(self, message: impl Into<String>) -> Result<T> {
        self.map_err(|e| e.into().context(message))
    }

    fn with_context<M: Into<String>>(self, message: impl FnOnce() -> M) -> Result<T> {
        self.map_err(|e| e.into().context(message()))
    }

    fn kind(self, kind: ErrorKind) -> Result<T> {
        self.map_err(|e| e.into().kind(kind))
    }
}

/// One entry of the [`ErrorLog`]: an error plus how often it happened.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    pub error: AppError,
    /// How many times this error was reported (repeats are collapsed into one report).
    pub count: u32,
    /// Dismissed reports stay in the log as history but are no longer shown.
    pub dismissed: bool,
    /// After a dismissal, repeats are counted silently until this time (egui input time in
    /// seconds; each repeat moves it forward), so an error raised on every frame can't reopen
    /// the popup forever.
    #[serde(skip)]
    pub muted_until: Option<f64>,
    /// When it was last reported. Repeats at the same time (the extra passes egui may run in
    /// one frame) don't add to `count`.
    #[serde(skip)]
    pub last_seen: Option<f64>,
}

/// Every error the app has seen, oldest first.
///
/// Repeats of a pending error only bump its count. Repeats of an error that was just dismissed
/// are counted silently for `mute_ms`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ErrorLog {
    pub reports: Vec<Report>,
    /// Maximum number of reports kept; the oldest (dismissed first) are dropped.
    pub capacity: usize,
    /// How long repeats of a dismissed error stay silent, in milliseconds.
    pub mute_ms: u64,
}

impl Default for ErrorLog {
    fn default() -> Self {
        Self::new(256)
    }
}

impl ErrorLog {
    pub fn new(capacity: usize) -> Self {
        Self { reports: Vec::new(), capacity: capacity.max(1), mute_ms: 1_500 }
    }

    fn mute_window(&self) -> f64 {
        self.mute_ms as f64 / 1000.0
    }

    /// Add an error at time `now` (seconds, e.g. `ui.input(|i| i.time)`). Returns `true` if it
    /// needs to be shown (new, or no longer muted), `false` if it only bumped the count of an
    /// existing report.
    pub fn push(&mut self, error: AppError, now: f64) -> bool {
        let mute = self.mute_window();
        if let Some(report) = self.reports.iter_mut().rev().find(|r| r.error.same_as(&error)) {
            let muted = report.muted_until.is_some_and(|until| now < until);
            if !report.dismissed || muted {
                if report.last_seen != Some(now) {
                    report.count = report.count.saturating_add(1);
                }
                report.last_seen = Some(now);
                if muted {
                    report.muted_until = Some(now + mute);
                }
                return false;
            }
        }
        let report =
            Report { error, count: 1, dismissed: false, muted_until: None, last_seen: Some(now) };
        self.reports.push(report);
        while self.reports.len() > self.capacity {
            let oldest = self.reports.iter().position(|r| r.dismissed).unwrap_or(0);
            self.reports.remove(oldest);
        }
        true
    }

    /// Pending (not dismissed) reports at or above `min`, newest first.
    pub fn pending(&self, min: Severity) -> Vec<&Report> {
        self.reports.iter().rev().filter(|r| !r.dismissed && r.error.severity >= min).collect()
    }

    pub fn has_pending(&self, min: Severity) -> bool {
        self.reports.iter().any(|r| !r.dismissed && r.error.severity >= min)
    }

    /// Dismiss the newest pending report at or above `min`; returns its severity.
    pub fn dismiss_newest(&mut self, min: Severity, now: f64) -> Option<Severity> {
        let until = now + self.mute_window();
        let report =
            self.reports.iter_mut().rev().find(|r| !r.dismissed && r.error.severity >= min)?;
        report.dismissed = true;
        report.muted_until = Some(until);
        Some(report.error.severity)
    }

    /// Dismiss every pending report at or above `min`; returns the highest severity dismissed.
    pub fn dismiss_all(&mut self, min: Severity, now: f64) -> Option<Severity> {
        let until = now + self.mute_window();
        let mut highest = None;
        for report in self.reports.iter_mut().filter(|r| !r.dismissed && r.error.severity >= min) {
            report.dismissed = true;
            report.muted_until = Some(until);
            highest = highest.max(Some(report.error.severity));
        }
        highest
    }

    pub fn latest(&self) -> Option<&Report> {
        self.reports.last()
    }

    pub fn clear(&mut self) {
        self.reports.clear();
    }

    pub fn len(&self) -> usize {
        self.reports.len()
    }

    pub fn is_empty(&self) -> bool {
        self.reports.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct Outer(Inner);
    #[derive(Debug)]
    struct Inner;
    impl fmt::Display for Outer {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("outer")
        }
    }
    impl fmt::Display for Inner {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("inner")
        }
    }
    impl std::error::Error for Outer {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            Some(&self.0)
        }
    }
    impl std::error::Error for Inner {}

    #[test]
    fn std_errors_keep_their_chain() {
        let error = AppError::from(Outer(Inner)).context("loading");
        assert_eq!(error.message, "loading");
        assert_eq!(error.causes, ["outer", "inner"]);
    }

    #[test]
    fn repeats_are_collapsed_and_muted_after_dismissal() {
        let mut log = ErrorLog::new(8);
        assert!(log.push(AppError::msg("boom"), 0.0));
        // A second egui pass of the same frame: not counted again.
        assert!(!log.push(AppError::msg("boom"), 0.0));
        assert!(!log.push(AppError::msg("boom"), 0.1));
        assert_eq!(log.pending(Severity::Info)[0].count, 2);
        assert_eq!(log.dismiss_newest(Severity::Info, 0.2), Some(Severity::Error));
        // Repeats right after a dismissal stay silent (and extend the mute)...
        assert!(!log.push(AppError::msg("boom"), 0.5));
        assert!(!log.push(AppError::msg("boom"), 1.9));
        assert!(!log.has_pending(Severity::Info));
        // ...until the mute window has passed without repeats.
        assert!(log.push(AppError::msg("boom"), 10.0));
        assert_eq!(log.len(), 2);
    }

    #[test]
    fn capacity_drops_dismissed_first() {
        let mut log = ErrorLog::new(2);
        log.push(AppError::msg("a"), 0.0);
        log.dismiss_newest(Severity::Info, 0.0);
        log.push(AppError::msg("b"), 0.0);
        log.push(AppError::msg("c"), 0.0);
        let messages: Vec<_> = log.reports.iter().map(|r| r.error.message.as_str()).collect();
        assert_eq!(messages, ["b", "c"]);
    }

    #[test]
    fn severity_filter() {
        let mut log = ErrorLog::default();
        log.push(AppError::msg("note").info(), 0.0);
        log.push(AppError::msg("bad"), 0.0);
        assert_eq!(log.pending(Severity::Warning).len(), 1);
        assert!(log.has_pending(Severity::Info));
    }
}
