//! Newline-delimited JSON-RPC 2.0 for the MCP server.
//!
//! One request is one line and one response is one line. A bad request is
//! answered with an error and never ends the loop; the transport only stops
//! when the client closes stdin.

use serde_json::{Value, json};

use crate::tools::{ToolContext, ToolService, definitions};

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
/// JSON-RPC `Invalid params`.
const INVALID_PARAMS: i64 = -32602;

/// Handles one line, returning the response line for a request that expects
/// one. Notifications, including `notifications/initialized`, return `None`.
///
/// A malformed line yields a `-32700` response rather than an error so the
/// caller can keep serving.
#[must_use]
pub fn handle_line(line: &str, tools: &ToolService<'_>) -> Option<String> {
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
    // A notification has no id and is silent. An id-bearing request for a
    // notification method is still a request and gets an error response.
    let id = id?;

    let response = match method {
        "initialize" => render_result(&id, &initialize_result()),
        "ping" => render_result(&id, &json!({})),
        "tools/list" => render_result(&id, &json!({ "tools": definitions() })),
        "tools/call" => match call_tool(object.get("params"), tools) {
            Ok(result) => render_result(&id, &result),
            Err(message) => render_error(&id, INVALID_PARAMS, &message),
        },
        _ => render_error(&id, METHOD_NOT_FOUND, "Method not found"),
    };
    Some(response)
}

/// Runs `tools/call` params. A missing tool name is a protocol-level invalid
/// params error; malformed arguments become an MCP tool result with
/// `isError: true`.
fn call_tool(params: Option<&Value>, tools: &ToolService<'_>) -> Result<Value, String> {
    let params = params
        .and_then(Value::as_object)
        .ok_or_else(|| String::from("tools/call requires a params object"))?;
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| String::from("tools/call requires a tool name"))?;
    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let context = ToolContext::system();
    Ok(tools.call(name, &arguments, &context))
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

    use super::{INVALID_PARAMS, METHOD_NOT_FOUND, PARSE_ERROR, PROTOCOL_VERSION, SERVER_NAME};
    use crate::run;
    use crate::run_with;
    use crate::tools::ToolService;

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
    fn an_id_bearing_notification_is_answered() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        let mut output = Vec::new();
        let tools = ToolService::new(&store, dir.path().join("mcp-audit.log"));
        run_with(
            Cursor::new(concat!(
                r#"{"jsonrpc":"2.0","id":10,"method":"notifications/initialized"}"#,
                "\n",
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                "\n",
            )),
            &mut output,
            &tools,
        )
        .unwrap();
        let responses: Vec<Value> = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();

        assert_eq!(responses.len(), 1, "only the id-bearing call answers");
        assert_eq!(responses[0]["id"], 10);
        assert_eq!(responses[0]["error"]["code"], METHOD_NOT_FOUND);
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
    fn tools_list_names_every_tool_with_a_schema_and_tools_call_runs_one() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        let mut output = Vec::new();
        let tools = ToolService::new(&store, dir.path().join("mcp-audit.log"));
        run_with(
            Cursor::new(concat!(
                r#"{"jsonrpc":"2.0","id":4,"method":"tools/list"}"#,
                "\n",
                r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"list_tasks"}}"#,
                "\n",
            )),
            &mut output,
            &tools,
        )
        .unwrap();
        let responses: Vec<Value> = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();

        assert_eq!(responses.len(), 2);
        let listed = responses[0]["result"]["tools"].as_array().unwrap();
        assert_eq!(listed.len(), 18, "all tools are advertised");
        let names: Vec<&str> = listed
            .iter()
            .filter_map(|tool| tool["name"].as_str())
            .collect();
        for expected in [
            "list_tasks",
            "get_task",
            "search_tasks",
            "day_report",
            "waiting_report",
            "project_health",
            "completion_history",
            "diagnostics",
            "day_plan",
            "plan_task",
            "unplan_task",
        ] {
            assert!(names.contains(&expected), "{expected} must be listed");
        }
        for tool in listed {
            assert!(
                tool["inputSchema"].is_object(),
                "every tool needs a JSON schema: {tool}"
            );
            let name = tool["name"].as_str().unwrap();
            assert_eq!(
                tool["annotations"]["readOnlyHint"],
                !crate::writes::is_write_tool(name)
            );
        }
        let by_name = |name: &str| listed.iter().find(|tool| tool["name"] == name).unwrap();
        assert_eq!(
            by_name("get_task")["inputSchema"]["required"],
            serde_json::json!(["id"])
        );
        assert_eq!(
            by_name("day_report")["inputSchema"]["required"],
            serde_json::json!(["from", "to"])
        );
        assert_eq!(
            by_name("list_tasks")["inputSchema"]["properties"]["limit"]["maximum"],
            serde_json::json!(500)
        );

        assert_eq!(responses[1]["result"]["isError"], false);
        let text = responses[1]["result"]["content"][0]["text"]
            .as_str()
            .unwrap();
        let payload: Value = serde_json::from_str(text).unwrap();
        assert!(payload["generated_at"].is_string());
        assert!(payload["tasks"].is_array());
    }

    #[test]
    fn tools_list_schemas_include_repeat() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        let mut output = Vec::new();
        let tools = ToolService::new(&store, dir.path().join("mcp-audit.log"));
        run_with(
            Cursor::new(concat!(
                r#"{"jsonrpc":"2.0","id":4,"method":"tools/list"}"#,
                "\n"
            )),
            &mut output,
            &tools,
        )
        .unwrap();
        let response: Value = serde_json::from_slice(&output).unwrap();
        let listed = response["result"]["tools"].as_array().unwrap();
        for name in ["create_task", "update_task"] {
            let tool = listed.iter().find(|tool| tool["name"] == name).unwrap();
            let properties = &tool["inputSchema"]["properties"];
            assert!(properties["repeat"].is_object(), "{name} takes repeat");
            assert!(
                properties["repeat_block"]["properties"]["start"].is_object(),
                "{name} takes repeat_block"
            );
        }
        let update = listed.iter().find(|t| t["name"] == "update_task").unwrap();
        assert_eq!(
            update["inputSchema"]["properties"]["repeat"]["type"],
            serde_json::json!(["string", "null"])
        );
    }

    #[test]
    fn malformed_tool_arguments_are_a_tool_error_and_the_loop_continues() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        let mut output = Vec::new();
        let tools = ToolService::new(&store, dir.path().join("mcp-audit.log"));
        run_with(
            Cursor::new(concat!(
                r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"list_tasks","arguments":{"limit":0}}}"#,
                "\n",
                r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#,
                "\n",
            )),
            &mut output,
            &tools,
        )
        .unwrap();
        let responses: Vec<Value> = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();

        assert_eq!(responses.len(), 2);
        assert_eq!(responses[0]["result"]["isError"], true);
        assert!(
            responses[0]["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("limit"),
            "the message names the bad argument: {}",
            responses[0]
        );
        assert_eq!(responses[1]["result"], serde_json::json!({}));
    }

    #[test]
    fn a_tool_call_without_a_name_is_invalid_params() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        let mut output = Vec::new();
        let tools = ToolService::new(&store, dir.path().join("mcp-audit.log"));
        run_with(
            Cursor::new(
                r#"{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"arguments":{}}}"#,
            ),
            &mut output,
            &tools,
        )
        .unwrap();
        let response: Value =
            serde_json::from_str(String::from_utf8(output).unwrap().trim()).unwrap();
        assert_eq!(response["error"]["code"], INVALID_PARAMS);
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

    /// Sends one `tools/call` line through [`super::handle_line`] and returns
    /// the tool's payload, failing the test on a JSON-RPC or tool error.
    fn call(tools: &ToolService<'_>, id: u32, name: &str, arguments: &Value) -> Value {
        let line = serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments },
        })
        .to_string();
        let response: Value =
            serde_json::from_str(&super::handle_line(&line, tools).unwrap()).unwrap();
        assert_eq!(response["id"], id, "{response}");
        let result = &response["result"];
        assert_eq!(result["isError"], false, "{name}: {response}");
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    /// Replaces each string equal to a key of `names` with its value, so a
    /// snapshot shows which id or date a field holds without the run's
    /// random ids or the real calendar.
    fn rename_strings(value: &mut Value, names: &[(String, &str)]) {
        match value {
            Value::String(text) => {
                if let Some((_, name)) = names.iter().find(|(raw, _)| raw == text) {
                    *value = Value::String((*name).to_owned());
                }
            }
            Value::Array(items) => {
                for item in items {
                    rename_strings(item, names);
                }
            }
            Value::Object(object) => {
                for item in object.values_mut() {
                    rename_strings(item, names);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn json_rpc_create_complete_get_recurring_task() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tally.db");
        let key = [7u8; 32];
        drop(tally_store::TaskStore::open(&path, &key).unwrap());
        let reader = tally_store::TaskStore::open_readonly(&path, &key).unwrap();
        let provider = tally_store::StaticKeyProvider::some(key);
        let tools = ToolService::new(&reader, dir.path().join("mcp-audit.log"))
            .with_writer(&path, &provider);
        // Writes run on the system clock, as the server does.
        let today = crate::tools::ToolContext::system().today;

        let created = call(
            &tools,
            1,
            "create_task",
            &serde_json::json!({
                "text": "Water the plants",
                "repeat": "every 3 days",
                "repeat_block": { "start": "15:00", "kind": "admin" },
            }),
        );
        let first = created["id"].as_str().unwrap().to_owned();

        let completed = call(
            &tools,
            2,
            "complete_task",
            &serde_json::json!({ "id": first }),
        );
        assert_eq!(completed["id"], first.as_str());
        let next = completed["next_id"].as_str().unwrap().to_owned();
        assert_ne!(next, first);
        let next_due = today.checked_add(jiff::Span::new().days(3)).unwrap();
        assert_eq!(completed["next_due_on"], next_due.to_string());

        let done = call(&tools, 3, "get_task", &serde_json::json!({ "id": first }));
        assert_eq!(done["task"]["state"], "done");

        let mut got = call(&tools, 4, "get_task", &serde_json::json!({ "id": next }));
        assert_eq!(got["task"]["id"], next.as_str());
        assert_eq!(got["task"]["recurrence"]["series_id"], first.as_str());
        rename_strings(
            &mut got,
            &[
                (first, "[first copy id]"),
                (next, "[next copy id]"),
                (today.to_string(), "[today]"),
                (next_due.to_string(), "[today + 3]"),
            ],
        );
        insta::assert_json_snapshot!(
            "json_rpc_get_recurring_task",
            got,
            {
                ".generated_at" => "[timestamp]",
                ".task.created_at" => "[timestamp]",
                ".task.updated_at" => "[timestamp]",
                ".task.activated_at" => "[timestamp]",
            }
        );
    }
}
