//! Newline-delimited JSON-RPC 2.0 for the read-only diagnostics server.
//!
//! One request is one line and one response is one line. A bad request is
//! answered with an error and never ends the loop; the transport only stops
//! when the client closes stdin.

use serde_json::{Value, json};
use tally_store::TaskStore;

/// Protocol revision this server implements.
pub const PROTOCOL_VERSION: &str = "2024-11-05";
/// Name reported to clients during `initialize`.
pub const SERVER_NAME: &str = "tally-mcp";

/// JSON-RPC `Parse error`.
const PARSE_ERROR: i64 = -32700;
/// JSON-RPC `Invalid Request`.
const INVALID_REQUEST: i64 = -32600;
/// JSON-RPC `Method not found`.
const METHOD_NOT_FOUND: i64 = -32601;
/// JSON-RPC `Internal error`.
const INTERNAL_ERROR: i64 = -32603;

/// Handles one line, returning the response line for a request that expects
/// one. Notifications, including `notifications/initialized`, return `None`.
///
/// A malformed line yields a `-32700` response rather than an error so the
/// caller can keep serving.
#[must_use]
pub fn handle_line(line: &str, _store: &TaskStore) -> Option<String> {
    let Ok(message) = serde_json::from_str::<Value>(line) else {
        return Some(parse_error());
    };
    let Some(object) = message.as_object() else {
        return Some(render_error(
            &Value::Null,
            INVALID_REQUEST,
            "Invalid Request",
        ));
    };
    let id = object.get("id").cloned();
    let Some(method) = object.get("method").and_then(Value::as_str) else {
        // A malformed request object is answered even without an id; only a
        // well-formed notification stays silent.
        let id = id.as_ref().unwrap_or(&Value::Null);
        return Some(render_error(id, INVALID_REQUEST, "Invalid Request"));
    };
    let id = id?;

    let response = match method {
        "initialize" => render_result(&id, &initialize_result()),
        "notifications/initialized" => return None,
        "ping" => render_result(&id, &json!({})),
        "tools/list" => render_result(&id, &json!({ "tools": [] })),
        "tools/call" => render_error(&id, INTERNAL_ERROR, "tools/call is not implemented yet"),
        _ => render_error(&id, METHOD_NOT_FOUND, "Method not found"),
    };
    Some(response)
}

/// The response line for a line that is not valid JSON (or not valid UTF-8).
#[must_use]
pub fn parse_error() -> String {
    render_error(&Value::Null, PARSE_ERROR, "Parse error")
}

/// Builds the `initialize` result: protocol revision, tools capability, and
/// the server identity.
fn initialize_result() -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        "capabilities": { "tools": {} },
        "serverInfo": {
            "name": SERVER_NAME,
            "version": env!("CARGO_PKG_VERSION"),
        },
    })
}

/// Renders a successful JSON-RPC response.
fn render_result(id: &Value, result: &Value) -> String {
    render(&json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// Renders a JSON-RPC error response.
fn render_error(id: &Value, code: i64, message: &str) -> String {
    render(&json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message },
    }))
}

/// Serializes a response. Serializing a `Value` cannot fail; the fallback is a
/// valid error line so a client still receives one response per request.
fn render(message: &Value) -> String {
    serde_json::to_string(message).unwrap_or_else(|_| {
        String::from(
            r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32603,"message":"Internal error"}}"#,
        )
    })
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use serde_json::Value;

    use super::{INTERNAL_ERROR, METHOD_NOT_FOUND, PARSE_ERROR, PROTOCOL_VERSION, SERVER_NAME};
    use crate::run;

    /// Serves `input` and returns the parsed response lines.
    fn exchange(store: &tally_store::TaskStore, input: &str) -> Vec<Value> {
        let mut output = Vec::new();
        run(Cursor::new(input), &mut output, store).unwrap();
        String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn store(dir: &tempfile::TempDir) -> tally_store::TaskStore {
        tally_store::TaskStore::open(&dir.path().join("tally.db"), &[7u8; 32]).unwrap()
    }

    #[test]
    fn initialize_answers_with_protocol_identity_and_notifications_stay_silent() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        let responses = exchange(
            &store,
            concat!(
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
                "\n",
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                "\n",
                r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
                "\n",
            ),
        );

        assert_eq!(responses.len(), 2, "the notification must not respond");
        let init = &responses[0];
        assert_eq!(init["id"], 1);
        assert_eq!(init["result"]["protocolVersion"], PROTOCOL_VERSION);
        assert_eq!(init["result"]["serverInfo"]["name"], SERVER_NAME);
        assert!(
            init["result"]["capabilities"]["tools"].is_object(),
            "the server must advertise the tools capability: {init}"
        );
        assert_eq!(responses[1]["result"], serde_json::json!({}));
    }

    #[test]
    fn malformed_json_returns_parse_error_and_the_loop_continues() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        let responses = exchange(
            &store,
            concat!(
                "{not json",
                "\n",
                r#"{"jsonrpc":"2.0","id":9,"method":"ping"}"#,
                "\n",
            ),
        );

        assert_eq!(responses.len(), 2);
        assert_eq!(responses[0]["error"]["code"], PARSE_ERROR);
        assert_eq!(responses[0]["id"], Value::Null);
        assert_eq!(responses[1]["id"], 9);
    }

    #[test]
    fn unknown_methods_are_method_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        let responses = exchange(
            &store,
            r#"{"jsonrpc":"2.0","id":3,"method":"tasks/write","params":{}}"#,
        );

        assert_eq!(responses.len(), 1);
        assert_eq!(responses[0]["error"]["code"], METHOD_NOT_FOUND);
        assert_eq!(responses[0]["id"], 3);
    }

    #[test]
    fn tools_list_is_empty_and_tools_call_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        let responses = exchange(
            &store,
            concat!(
                r#"{"jsonrpc":"2.0","id":4,"method":"tools/list"}"#,
                "\n",
                r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"list_tasks"}}"#,
                "\n",
            ),
        );

        assert_eq!(responses.len(), 2);
        assert_eq!(responses[0]["result"]["tools"], serde_json::json!([]));
        assert_eq!(responses[1]["error"]["code"], INTERNAL_ERROR);
        assert_eq!(responses[1]["id"], 5);
    }

    #[test]
    fn an_invalid_request_object_without_an_id_is_answered() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        let responses = exchange(&store, r#"{"jsonrpc":"2.0"}"#);

        assert_eq!(responses.len(), 1, "only valid notifications stay silent");
        assert_eq!(responses[0]["error"]["code"], -32600);
        assert_eq!(responses[0]["id"], Value::Null);
    }
}
