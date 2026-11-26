//! Messages into the UI thread from anywhere: [`EventSender`] (cheap to clone, `Send`) and
//! [`EventQueue`] (owned by the app, drained at the start of every frame).
//!
//! Sending wakes the UI (`request_repaint`), so background threads can deliver results,
//! progress and errors while no input arrives.

use std::fmt;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};

use crate::action::Action;
use crate::app::App;
use crate::error::{AppError, Result, panic};
use crate::name::Name;

/// Work to run on the UI thread with the whole app at hand.
pub type Task = Box<dyn FnOnce(&mut App) -> Result<()> + Send>;

/// One message. (Not serde/Clone: [`Event::Run`] carries a closure.)
pub enum Event {
    /// An action to apply.
    Action(Action),
    /// An error to log and show.
    Error(AppError),
    /// A closure to run on the UI thread, e.g. to hand a background result to a component.
    Run(Task),
}

impl fmt::Debug for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Event::Action(action) => f.debug_tuple("Action").field(action).finish(),
            Event::Error(error) => f.debug_tuple("Error").field(error).finish(),
            Event::Run(_) => f.write_str("Run(..)"),
        }
    }
}

/// Sends [`Event`]s to the app from any thread.
#[derive(Clone)]
pub struct EventSender {
    tx: Sender<Event>,
    waker: Arc<OnceLock<egui::Context>>,
}

impl fmt::Debug for EventSender {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventSender").field("attached", &self.waker.get().is_some()).finish()
    }
}

impl EventSender {
    /// Queue an event and wake the UI. Returns `false` if the app is gone.
    pub fn send(&self, event: Event) -> bool {
        let sent = self.tx.send(event).is_ok();
        if let Some(ctx) = self.waker.get() {
            ctx.request_repaint();
        }
        sent
    }

    pub fn action(&self, action: Action) -> bool {
        self.send(Event::Action(action))
    }

    pub fn error(&self, error: impl Into<AppError>) -> bool {
        self.send(Event::Error(error.into()))
    }

    /// Run `task` on the UI thread at the start of the next frame.
    pub fn run(&self, task: impl FnOnce(&mut App) -> Result<()> + Send + 'static) -> bool {
        self.send(Event::Run(Box::new(task)))
    }

    /// Run `job` on a new thread. An `Err` or a panic becomes an error in the popup (with
    /// `origin`), and the UI wakes up for it.
    pub fn spawn(
        &self,
        origin: impl Into<Name>,
        job: impl FnOnce(&EventSender) -> Result<()> + Send + 'static,
    ) -> JoinHandle<()> {
        let sender = self.clone();
        let origin = origin.into();
        thread::spawn(move || {
            let outcome = panic::catch(|| job(&sender)).and_then(|result| result);
            if let Err(error) = outcome {
                sender.error(error.origin(origin));
            }
        })
    }

    /// The egui context, once the app has drawn its first frame (for `request_repaint_after`
    /// and friends).
    pub fn context(&self) -> Option<&egui::Context> {
        self.waker.get()
    }
}

/// The receiving end, owned by the app.
pub struct EventQueue {
    sender: EventSender,
    rx: Receiver<Event>,
}

impl fmt::Debug for EventQueue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventQueue").field("sender", &self.sender).finish_non_exhaustive()
    }
}

impl Default for EventQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl EventQueue {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self { sender: EventSender { tx, waker: Arc::default() }, rx }
    }

    pub fn sender(&self) -> EventSender {
        self.sender.clone()
    }

    /// Let senders wake this context. Only the first call has an effect.
    pub fn attach(&self, ctx: &egui::Context) {
        let _ = self.sender.waker.set(ctx.clone());
    }

    pub fn try_recv(&self) -> Option<Event> {
        self.rx.try_recv().ok()
    }
}
