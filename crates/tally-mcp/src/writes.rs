//! The write tools as one function over a [`Controller`].
//!
//! `tally-mcp` runs it
//! on its own controller under the vault lock when Tally is closed, and the
//! app runs it on its live controller when the request arrives over the app
//! bridge ([`crate::app_bridge`]), so a write is the same domain command
//! either way and stays undoable in Tally.

use serde_json::{Map, Value, json};
use tally_core::{
    BlockId, BlockKind, Change, Command, Controller, LocalDate, PreferredBlock, Priority,
    Recurrence, TaskSink, parse_rule,
};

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
        "create_task" => return create_task(controller, object),
        "update_task" => {
            let commands = update_commands(controller, arguments)?;
            dispatch_all(controller, commands)?;
            return Ok(json!({ "id": object.get("id").and_then(Value::as_str) }));
        }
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
    if let Change::Recurred {
        id, next, next_due, ..
    } = change
    {
        return Ok(json!({
            "id": id.to_string(),
            "next_id": next.to_string(),
            "next_due_on": next_due.to_string(),
        }));
    }
    let id = object.get("id").and_then(Value::as_str).map(str::to_owned);
    Ok(block_out.map_or_else(
        || json!({ "id": id }),
        |block| json!({ "id": id, "block_id": block.to_string() }),
    ))
}

/// Dispatches `commands` as one undo entry.
fn dispatch_all<S: TaskSink>(
    controller: &mut Controller<S>,
    mut commands: Vec<Command>,
) -> Result<(), ToolError> {
    let result = if commands.len() == 1 {
        controller.dispatch(commands.remove(0)).map(|_| ())
    } else {
        controller.dispatch_group(commands).map(|_| ())
    };
    result.map_err(|error| ToolError::new(error.to_string()))
}

/// `create_task`: a capture, plus the repeat rule and block when given, as one
/// undo entry.
fn create_task<S: TaskSink>(
    controller: &mut Controller<S>,
    object: &Map<String, Value>,
) -> Result<Value, ToolError> {
    reject_unknown_keys(object, &["text", "repeat", "repeat_block"])?;
    let text = optional_str(object, "text")?.ok_or_else(|| ToolError::new("text is required"))?;
    // A bare "monthly" or "weekly" takes its day from the captured due date,
    // as `*monthly` in the text does; a capture with no due date uses today.
    let default_date = controller
        .capture_preview(text, None)
        .ok()
        .and_then(|draft| draft.due_on)
        .unwrap_or_else(|| controller.today());
    let rule = optional_str(object, "repeat")?
        .map(|input| parse_repeat(input, default_date))
        .transpose()?;
    let block = repeat_block(object, None)?;
    if rule.is_none() && block.is_some() {
        return Err(ToolError::new("repeat_block needs a repeat rule"));
    }
    let capture = Command::Capture(text.to_owned());
    let changes = match rule {
        None => vec![
            controller
                .dispatch(capture)
                .map_err(|error| ToolError::new(error.to_string()))?,
        ],
        Some(rule) => controller
            .dispatch_then(capture, |change| match change {
                Change::Captured(id) => vec![Command::SetRecurrence {
                    id: *id,
                    rule: Some(rule),
                    block,
                }],
                _ => Vec::new(),
            })
            .map_err(|error| ToolError::new(error.to_string()))?,
    };
    let id = changes.iter().find_map(|change| match change {
        Change::Captured(id) => Some(id.to_string()),
        _ => None,
    });
    Ok(json!({ "id": id }))
}

/// `repeat` text as a rule; `default_date` supplies the day of a bare
/// "monthly" or "weekly".
fn parse_repeat(input: &str, default_date: LocalDate) -> Result<Recurrence, ToolError> {
    parse_rule(input, default_date).ok_or_else(|| ToolError::new("repeat: not a repeat rule"))
}

/// `repeat_block`: `current` when absent, `None` for `null`, else
/// `{start: "HH:MM", kind: "deep"|"reactive"|"admin"}`.
fn repeat_block(
    object: &Map<String, Value>,
    current: Option<PreferredBlock>,
) -> Result<Option<PreferredBlock>, ToolError> {
    let invalid = || ToolError::new("repeat_block must be {start: \"HH:MM\", kind}");
    match object.get("repeat_block") {
        None => Ok(current),
        Some(Value::Null) => Ok(None),
        Some(Value::Object(block)) => {
            reject_unknown_keys(block, &["start", "kind"]).map_err(|_| invalid())?;
            let start = block
                .get("start")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            let start_min = parse_clock(start)
                .ok_or_else(|| ToolError::new("repeat_block.start must be HH:MM, such as 09:00"))?;
            let kind = match block.get("kind").and_then(Value::as_str) {
                Some("deep") => BlockKind::Deep,
                Some("reactive") => BlockKind::Reactive,
                Some("admin") => BlockKind::Admin,
                _ => {
                    return Err(ToolError::new(
                        "repeat_block.kind must be deep, reactive or admin",
                    ));
                }
            };
            Ok(Some(PreferredBlock { start_min, kind }))
        }
        Some(_) => Err(invalid()),
    }
}

/// `update_task`: omitted fields keep their value, `null` clears.
///
/// Ordered like the Details save: `[SetRecurrence(None), EditTask]` when the
/// rule is cleared (so a cleared due date is not refused as a recurring
/// task's), `[EditTask, SetRecurrence]` when it is set or changed (so the new
/// rule snaps the edited due date), and `[EditTask]` when it is unchanged.
fn update_commands<S: TaskSink>(
    controller: &Controller<S>,
    arguments: &Value,
) -> Result<Vec<Command>, ToolError> {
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
            "repeat",
            "repeat_block",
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
    let edit = Command::EditTask {
        id,
        title,
        notes,
        due_on,
        deadline_on,
        priority,
        project,
        section,
    };
    let rule = if object.contains_key("repeat") {
        optional_str(object, "repeat")?
            .map(|input| parse_repeat(input, due_on.unwrap_or_else(|| controller.today())))
            .transpose()?
    } else {
        task.recurrence
    };
    let block = repeat_block(object, task.pref_block)?;
    if rule.is_none() && block.is_some() && object.contains_key("repeat_block") {
        return Err(ToolError::new("repeat_block needs a repeat rule"));
    }
    let block = rule.and(block);
    if rule == task.recurrence && block == task.recurrence.and(task.pref_block) {
        return Ok(vec![edit]);
    }
    let set = Command::SetRecurrence { id, rule, block };
    Ok(if rule.is_none() {
        vec![set, edit]
    } else {
        vec![edit, set]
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
