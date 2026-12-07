//! The write tools as one function over a [`Controller`].
//!
//! `tally-mcp` runs it
//! on its own controller under the vault lock when Tally is closed, and the
//! app runs it on its live controller when the request arrives over the app
//! bridge ([`crate::app_bridge`]), so a write is the same domain command
//! either way and stays undoable in Tally.

use serde_json::{Value, json};
use tally_core::{BlockId, Change, Command, Controller, LocalDate, Priority, TaskSink};

use crate::tools::{
    ToolError, arguments_object, optional_date, optional_str, optional_u64, reject_unknown_keys,
    required_id,
};

/// Every tool that changes the vault.
pub const WRITE_TOOLS: [&str; 9] = [
    "create_task",
    "update_task",
    "complete_task",
    "drop_task",
    "accept_task",
    "start_task",
    "resume_task",
    "plan_task",
    "unplan_task",
];

/// Whether `name` changes the vault.
#[must_use]
pub fn is_write_tool(name: &str) -> bool {
    WRITE_TOOLS.contains(&name)
}

/// Runs write tool `name` on `controller` as one domain command.
///
/// Builds the command from the arguments and dispatches it (one undo entry).
/// Returns the payload without `generated_at`: `{"id": ...}`, and for
/// `plan_task` the block too.
///
/// # Errors
///
/// Returns [`ToolError`] for malformed arguments or a refused command.
pub fn apply_write<S: TaskSink>(
    controller: &mut Controller<S>,
    name: &str,
    arguments: &Value,
) -> Result<Value, ToolError> {
    let object = arguments_object(arguments)?;
    let mut block_out: Option<BlockId> = None;
    let command = match name {
        "create_task" => {
            reject_unknown_keys(object, &["text"])?;
            let text =
                optional_str(object, "text")?.ok_or_else(|| ToolError::new("text is required"))?;
            Command::Capture(text.to_owned())
        }
        "update_task" => update_command(controller, arguments)?,
        "complete_task" | "drop_task" | "accept_task" | "start_task" | "resume_task"
        | "unplan_task" => {
            reject_unknown_keys(object, &["id"])?;
            let id = required_id(object, "id")?;
            match name {
                "complete_task" => Command::Complete(id),
                "drop_task" => Command::Drop(id),
                "accept_task" => Command::Accept(id),
                "start_task" => Command::Start(id),
                "unplan_task" => Command::UnplanTask(id),
                _ => Command::ResumeWaiting(id),
            }
        }
        "plan_task" => {
            reject_unknown_keys(object, &["id", "block_id", "date", "start"])?;
            let task = required_id(object, "id")?;
            let block = plan_target(controller, arguments)?;
            block_out = Some(block);
            Command::PlanInto { task, block }
        }
        _ => return Err(ToolError::new("unknown write tool")),
    };
    let change = controller
        .dispatch(command)
        .map_err(|error| ToolError::new(error.to_string()))?;
    let id = match change {
        Change::Captured(id) => Some(id.to_string()),
        _ => object.get("id").and_then(Value::as_str).map(str::to_owned),
    };
    Ok(block_out.map_or_else(
        || json!({ "id": id }),
        |block| json!({ "id": id, "block_id": block.to_string() }),
    ))
}

/// `update_task`: omitted fields keep their value, `null` clears.
fn update_command<S: TaskSink>(
    controller: &Controller<S>,
    arguments: &Value,
) -> Result<Command, ToolError> {
    let object = arguments_object(arguments)?;
    reject_unknown_keys(
        object,
        &[
            "id",
            "title",
            "notes",
            "due_on",
            "deadline_on",
            "priority",
            "project_id",
            "section_id",
        ],
    )?;
    let id = required_id(object, "id")?;
    let task = controller
        .get(id)
        .ok_or_else(|| ToolError::new(format!("task not found: {id}")))?;
    let title = optional_str(object, "title")?.map_or(task.title, str::to_owned);
    let notes = if object.contains_key("notes") {
        optional_str(object, "notes")?.map(str::to_owned)
    } else {
        task.notes
    };
    let due_on = if object.contains_key("due_on") {
        optional_date(object, "due_on")?
    } else {
        task.due_on
    };
    let deadline_on = if object.contains_key("deadline_on") {
        optional_date(object, "deadline_on")?
    } else {
        task.deadline_on
    };
    let priority = match optional_u64(object, "priority")? {
        None => task.priority,
        Some(1) => Priority::P1,
        Some(2) => Priority::P2,
        Some(3) => Priority::P3,
        Some(4) => Priority::P4,
        Some(_) => return Err(ToolError::new("priority must be 1 through 4")),
    };
    let project = if object.contains_key("project_id") {
        optional_str(object, "project_id")?
            .map(|v| v.parse().map_err(|_| ToolError::new("invalid project_id")))
            .transpose()?
    } else {
        task.project_id
    };
    let section = if object.contains_key("section_id") {
        optional_str(object, "section_id")?
            .map(|v| v.parse().map_err(|_| ToolError::new("invalid section_id")))
            .transpose()?
    } else {
        task.section_id
    };
    Ok(Command::EditTask {
        id,
        title,
        notes,
        due_on,
        deadline_on,
        priority,
        project,
        section,
    })
}

/// The block `plan_task` names: `block_id`, or a `date` plus the block's
/// `start` ("HH:MM"). A today-or-later day without blocks gets its weekday
/// template first, as opening it in Tally does, so a template slot from
/// `day_plan` can be planned into directly.
fn plan_target<S: TaskSink>(
    controller: &mut Controller<S>,
    arguments: &Value,
) -> Result<BlockId, ToolError> {
    let object = arguments_object(arguments)?;
    if let Some(text) = optional_str(object, "block_id")? {
        return text.parse().map_err(|_| ToolError::new("invalid block_id"));
    }
    let date: LocalDate = optional_date(object, "date")?
        .ok_or_else(|| ToolError::new("pass block_id, or date and start"))?;
    let start = optional_str(object, "start")?
        .ok_or_else(|| ToolError::new("pass block_id, or date and start"))?;
    let start_min =
        parse_clock(start).ok_or_else(|| ToolError::new("start must be HH:MM, such as 09:00"))?;
    if date >= controller.today() && controller.blocks(date).is_empty() {
        controller
            .materialise_day(date)
            .map_err(|error| ToolError::new(error.to_string()))?;
    }
    controller
        .blocks(date)
        .into_iter()
        .find(|block| block.start_min == start_min)
        .map(|block| block.id)
        .ok_or_else(|| ToolError::new(format!("no block starts at {start} on {date}")))
}

/// "09:00" → 540.
pub(crate) fn parse_clock(text: &str) -> Option<u16> {
    let (hours, minutes) = text.trim().split_once(':')?;
    let hours: u16 = hours.parse().ok()?;
    let minutes: u16 = minutes.parse().ok()?;
    (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
}
