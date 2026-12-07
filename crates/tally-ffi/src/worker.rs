//! The worker thread that owns the session state.
//!
//! `UniFFI` objects must be `Send + Sync`, but [`tally_shell::Shell`] shares
//! its caches through `Rc`, so it can never cross threads. The worker thread
//! builds the state and runs every call: an exported method sends a closure
//! over a channel and waits for the reply, so calls stay synchronous for
//! Swift. No `unsafe` is needed. Dropping the worker closes the channel and
//! joins the thread, so the state (and the vault lock it holds) is gone
//! before the drop returns.

use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;

use crate::error::StartupError;
use crate::session::SessionState;

type Job = Box<dyn FnOnce(&mut SessionState) + Send>;

/// The worker thread and the channel feeding it.
#[derive(Debug)]
pub struct Worker {
    jobs: Option<mpsc::Sender<Job>>,
    thread: Option<JoinHandle<()>>,
    /// The sender other threads (the app bridge) use. Emptied before the
    /// worker joins, so a handle never keeps the session alive.
    shared: Arc<Mutex<Option<mpsc::Sender<Job>>>>,
}

/// Runs jobs on the worker from another thread, until the worker drops.
#[derive(Debug, Clone)]
pub struct WorkerHandle(Arc<Mutex<Option<mpsc::Sender<Job>>>>);

impl WorkerHandle {
    /// Like [`Worker::call`]; `None` once the worker has stopped.
    pub fn call<R: Send + 'static>(
        &self,
        job: impl FnOnce(&mut SessionState) -> R + Send + 'static,
    ) -> Option<R> {
        let (reply, result) = mpsc::sync_channel(1);
        let job: Job = Box::new(move |state| {
            let _ = reply.send(job(state));
        });
        self.0.lock().ok()?.as_ref()?.send(job).ok()?;
        result.recv().ok()
    }
}

impl Worker {
    /// Starts the worker, which builds its state with `open` and then serves
    /// calls until the worker drops.
    ///
    /// # Errors
    ///
    /// Returns what `open` returned, or a [`StartupError`] when the thread
    /// cannot start or stops while opening.
    pub fn open(
        open: impl FnOnce() -> Result<SessionState, StartupError> + Send + 'static,
    ) -> Result<Self, StartupError> {
        let (jobs, inbox) = mpsc::channel::<Job>();
        let (ready, opened) = mpsc::sync_channel::<Result<(), StartupError>>(1);
        let thread = std::thread::Builder::new()
            .name("tally-session".to_owned())
            .spawn(move || {
                let mut state = match open() {
                    Ok(state) => state,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                if ready.send(Ok(())).is_err() {
                    return;
                }
                while let Ok(job) = inbox.recv() {
                    job(&mut state);
                }
            })
            .map_err(|error| {
                StartupError::plain(
                    format!("could not start the session thread: {error}"),
                    "Quit Tally and open it again.",
                )
            })?;
        opened.recv().map_err(|_| {
            StartupError::plain(
                "the session thread stopped while opening the vault",
                "Quit Tally and open it again.",
            )
        })??;
        Ok(Self {
            shared: Arc::new(Mutex::new(Some(jobs.clone()))),
            jobs: Some(jobs),
            thread: Some(thread),
        })
    }

    /// A handle for other threads.
    pub fn handle(&self) -> WorkerHandle {
        WorkerHandle(Arc::clone(&self.shared))
    }

    /// Runs `job` on the worker and waits for its result; `None` when the
    /// worker has stopped (only after a panic, which the lints rule out).
    pub fn call<R: Send + 'static>(
        &self,
        job: impl FnOnce(&mut SessionState) -> R + Send + 'static,
    ) -> Option<R> {
        let (reply, result) = mpsc::sync_channel(1);
        let job: Job = Box::new(move |state| {
            let _ = reply.send(job(state));
        });
        self.jobs.as_ref()?.send(job).ok()?;
        result.recv().ok()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Closing the channel ends the worker's loop; joining waits for the
        // shell (and the vault lock) to be dropped.
        self.jobs = None;
        if let Ok(mut shared) = self.shared.lock() {
            *shared = None;
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
