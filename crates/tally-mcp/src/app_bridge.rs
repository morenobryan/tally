//! The app bridge, for writes while Tally runs.
//!
//! Tally holds the vault lock while it runs, so `tally-mcp`
//! hands write tools to the app instead, over a Unix socket beside the vault
//! (`app.sock`, mode 0600 in the 0700 support folder). The app runs them on
//! its live controller ([`crate::writes::apply_write`]), so the change shows at
//! once and is undoable in Tally. With Tally closed there is no socket and
//! `tally-mcp` writes under the lock itself.
//!
//! One request per connection, newline-delimited JSON:
//! `{"tool": "...", "arguments": {...}}` → `{"ok": {...}}` or `{"error": "..."}`.

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use crate::tools::ToolError;

/// How long either side waits for the other before giving up.
const TIMEOUT: Duration = Duration::from_secs(15);
/// The longest request line the app accepts.
const MAX_REQUEST: u64 = 1 << 20;

/// The socket beside the vault at `vault`.
#[must_use]
pub fn socket_path(vault: &Path) -> PathBuf {
    vault.with_file_name("app.sock")
}

/// Sends write tool `name` to the running app. `None` when no app is
/// listening (no socket, or a stale one), so the caller writes itself.
#[must_use]
pub fn forward(socket: &Path, name: &str, arguments: &Value) -> Option<Result<Value, ToolError>> {
    let mut stream = UnixStream::connect(socket).ok()?;
    Some(exchange(&mut stream, name, arguments))
}

fn exchange(stream: &mut UnixStream, name: &str, arguments: &Value) -> Result<Value, ToolError> {
    let fail = |error: std::io::Error| ToolError::new(format!("Tally did not answer: {error}"));
    stream.set_read_timeout(Some(TIMEOUT)).map_err(fail)?;
    stream.set_write_timeout(Some(TIMEOUT)).map_err(fail)?;
    let request = json!({ "tool": name, "arguments": arguments });
    writeln!(stream, "{request}").map_err(fail)?;
    let mut line = String::new();
    BufReader::new(&*stream)
        .read_line(&mut line)
        .map_err(fail)?;
    let reply: Value = serde_json::from_str(&line)
        .map_err(|_| ToolError::new("Tally sent an unreadable reply"))?;
    if let Some(ok) = reply.get("ok") {
        return Ok(ok.clone());
    }
    let message = reply
        .get("error")
        .and_then(Value::as_str)
        .unwrap_or("Tally refused the request");
    Err(ToolError::new(message))
}

/// The app's side of one connection: reads the request, runs `handle` with
/// the tool name and arguments, and writes its answer back.
///
/// # Errors
///
/// Returns the I/O error when the connection fails; a malformed request is
/// answered with an error instead.
pub fn serve_connection(
    stream: UnixStream,
    handle: impl FnOnce(&str, &Value) -> Result<Value, String>,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let mut line = String::new();
    BufReader::new(std::io::Read::take(&stream, MAX_REQUEST)).read_line(&mut line)?;
    let reply = serde_json::from_str::<Value>(&line).map_or_else(
        |_| json!({ "error": "malformed request" }),
        |request| match request.get("tool").and_then(Value::as_str) {
            Some(tool) if crate::writes::is_write_tool(tool) => {
                let arguments = request
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                handle(tool, &arguments).map_or_else(
                    |message| json!({ "error": message }),
                    |payload| json!({ "ok": payload }),
                )
            }
            _ => json!({ "error": "not a write tool" }),
        },
    );
    let mut stream = stream;
    writeln!(stream, "{reply}")
}
