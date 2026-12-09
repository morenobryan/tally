//! The app's end of the MCP bridge ([`tally_mcp::app_bridge`]).
//!
//! While the session is open it listens on `app.sock` beside the vault and runs each
//! write tool on the live controller through the worker, so an MCP client
//! can change tasks while Tally holds the vault lock. Every write lands as
//! one undo entry, the screens rebuild, and the Swift side hears about it
//! through [`VaultObserver`] so the window repaints.

use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::worker::WorkerHandle;

/// Told when something outside the window changed the vault.
#[uniffi::export(with_foreign)]
pub trait VaultObserver: Send + Sync {
    /// The vault changed (an MCP write); re-read every screen.
    fn vault_changed(&self);
}

/// Where the session keeps its observer, shared with the bridge thread.
#[derive(Clone, Default)]
pub struct ObserverSlot(Arc<Mutex<Option<Arc<dyn VaultObserver>>>>);

impl std::fmt::Debug for ObserverSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ObserverSlot")
    }
}

impl ObserverSlot {
    /// Replaces the observer.
    pub fn set(&self, observer: Arc<dyn VaultObserver>) {
        if let Ok(mut slot) = self.0.lock() {
            *slot = Some(observer);
        }
    }

    fn notify(&self) {
        let current = self.0.lock().ok().and_then(|slot| slot.clone());
        if let Some(current) = current {
            current.vault_changed();
        }
    }
}

/// The listening thread; dropping it stops listening and removes the socket.
pub struct AppBridge {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    socket: PathBuf,
}

impl std::fmt::Debug for AppBridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppBridge")
            .field("socket", &self.socket)
            .finish_non_exhaustive()
    }
}

/// How often the accept loop checks whether to stop.
const POLL: Duration = Duration::from_millis(150);

impl AppBridge {
    /// Listens beside `vault`. `None` when the socket cannot be bound (the
    /// app still works; MCP writes then need Tally closed).
    pub fn start(vault: &Path, worker: WorkerHandle, observer: ObserverSlot) -> Option<Self> {
        let socket = tally_mcp::app_bridge::socket_path(vault);
        // A socket left by a crashed run would refuse the bind; the vault
        // lock guarantees no other Tally is serving this vault.
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket)
            .inspect_err(|error| eprintln!("tally: MCP bridge unavailable: {error}"))
            .ok()?;
        let _ = std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600));
        listener.set_nonblocking(true).ok()?;
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let stop = Arc::clone(&stop);
            std::thread::Builder::new()
                .name("tally-mcp-bridge".to_owned())
                .spawn(move || serve(&listener, &stop, &worker, &observer))
                .ok()?
        };
        Some(Self {
            stop,
            thread: Some(thread),
            socket,
        })
    }
}

impl Drop for AppBridge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_file(&self.socket);
    }
}

fn serve(
    listener: &UnixListener,
    stop: &AtomicBool,
    worker: &WorkerHandle,
    observer: &ObserverSlot,
) {
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let mut changed = false;
                let _ = tally_mcp::app_bridge::serve_connection(stream, |tool, arguments| {
                    let tool = tool.to_owned();
                    let arguments = arguments.clone();
                    let (result, wrote) = worker
                        .call(move |state| {
                            let Some(controller) = state.shell.controller.as_mut() else {
                                return (Err("Tally is quitting".to_owned()), false);
                            };
                            // A refused write can still have written:
                            // `plan_task` by date opens the day's template
                            // blocks before planning into one. Whenever the
                            // vault changed, the screens rebuild and the
                            // window hears about it.
                            let before = controller.sink().total_changes();
                            let result =
                                tally_mcp::writes::apply_write(controller, &tool, &arguments)
                                    .map_err(|error| error.message().to_owned());
                            let wrote =
                                result.is_ok() || controller.sink().total_changes() != before;
                            if wrote {
                                state.shell.refresh_after_write();
                            }
                            (result, wrote)
                        })
                        .unwrap_or_else(|| (Err("Tally is quitting".to_owned()), false));
                    changed |= wrote;
                    result
                });
                if changed {
                    observer.notify();
                }
            }
            // Nothing waiting (WouldBlock) or a failed accept: wait and retry.
            Err(_) => std::thread::sleep(POLL),
        }
    }
}
