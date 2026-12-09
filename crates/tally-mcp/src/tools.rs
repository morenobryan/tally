//! MCP tools and diagnostic reports.
//!
//! Every handler reads the vault through [`TaskStore`]'s read methods and
//! returns plain JSON with `generated_at` and the normalized filters. Nothing
//! here writes through the domain controller under the exclusive vault lock. The audit line
//! which records the tool, filters, and row count — never a title or notes.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use jiff::ToSpan as _;
use jiff::tz::TimeZone;
use serde_json::{Map, Value, json};
use tally_core::{
    Block, BlockId, BlockKind, Clock, Controller, ControllerSeed, Event, EventKind, Kind,
    LocalDate, PersonId, Priority, ProjectId, State, SystemClock, Task, TaskId, Timestamp,
    UNDO_LIMIT, parse_stored_cap, settings_key,
};
use tally_store::{KeyProvider, StoreError, TaskStore, VaultLock};

/// Maximum rows any list-shaped tool returns in one call.
pub const MAX_LIMIT: usize = 500;
/// Default row count for list-shaped tools.
pub const DEFAULT_LIMIT: usize = 100;
/// Longest date range a report or filtered list accepts.
pub const MAX_RANGE_DAYS: i64 = 366;
/// Cap for unbounded report collections such as waiting items and projects.
pub const REPORT_ROW_CAP: usize = 500;
/// Active, unstarted tasks older than this many days are stale.
pub const STALE_ACTIVE_DAYS: i64 = 14;

/// Returns whether `name` is one of the advertised tools.
fn is_known_tool(name: &str) -> bool {
    definitions()
        .iter()
        .any(|tool| tool.get("name").and_then(Value::as_str) == Some(name))
}

/// A malformed tool argument or a failed read, rendered as an MCP tool error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolError {
    message: String,
}

impl ToolError {
    /// Builds a tool error from a message.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// Returns the message shown to the client.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ToolError {}

impl From<StoreError> for ToolError {
    fn from(error: StoreError) -> Self {
        Self::new(format!("could not read the vault: {error}"))
    }
}

/// The clock sample a tool call uses.
///
/// `today` and `zone` come from the same sample as `now`, so a report cannot
/// mix two dates across midnight. Tests construct one directly instead of
/// reading the system clock.
#[derive(Debug, Clone)]
pub struct ToolContext {
    /// The instant stamped into `generated_at` and audit lines.
    pub now: Timestamp,
    /// The local civil date used for ageing and "due today" decisions.
    pub today: LocalDate,
    /// The zone used to place stored instants on local dates.
    pub zone: TimeZone,
}

impl ToolContext {
    /// Samples the system clock and its local timezone.
    #[must_use]
    pub fn system() -> Self {
        let clock = SystemClock;
        let now = clock.now_utc();
        let (today, zone) = clock.local_calendar(now);
        Self { now, today, zone }
    }

    /// Returns the local civil date containing `at`.
    #[must_use]
    pub fn date_of(&self, at: Timestamp) -> LocalDate {
        at.to_zoned_datetime(self.zone.clone()).date()
    }

    /// Returns whole days from `earlier` through `today`, never negative.
    #[must_use]
    pub fn days_waiting(&self, earlier: LocalDate) -> i64 {
        self.today
            .since(earlier)
            .map_or(0, |span| i64::from(span.get_days()))
            .max(0)
    }

    /// Returns whether the local date of `at` falls in `[from, to]`.
    #[must_use]
    pub fn in_range(&self, at: Timestamp, from: LocalDate, to: LocalDate) -> bool {
        let date = self.date_of(at);
        date >= from && date <= to
    }

    /// Returns the first valid local instant on `date`.
    ///
    /// Most days this is midnight. In a DST gap where 00:00 does not exist,
    /// the search walks forward minute by minute to the first valid instant
    /// after midnight instead of falling back to `now`.
    #[must_use]
    pub fn start_of_day(&self, date: LocalDate) -> Timestamp {
        for minute in 0..1440_u16 {
            let Ok(hour) = i8::try_from(minute / 60) else {
                continue;
            };
            let Ok(minute) = i8::try_from(minute % 60) else {
                continue;
            };
            if let Ok(zoned) = date
                .at(hour, minute, 0, 0)
                .to_zoned_datetime(self.zone.clone())
            {
                return zoned.timestamp();
            }
        }
        self.now
    }
}

/// A normalized tool result plus what the audit line needs.
#[derive(Debug, Clone)]
pub struct ToolOutcome {
    /// The JSON payload returned to the client.
    pub payload: Value,
    /// Number of records the call returned.
    pub rows: usize,
    /// Filters with only validated values, safe to append to the audit log.
    pub audit_filters: Value,
}

/// The tool dispatcher.
pub struct ToolService<'a> {
    store: &'a TaskStore,
    audit_path: PathBuf,
    writer: Option<(&'a Path, &'a dyn KeyProvider)>,
}

impl fmt::Debug for ToolService<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ToolService")
            .field("audit_path", &self.audit_path)
            .field("writes_enabled", &self.writer.is_some())
            .finish_non_exhaustive()
    }
}

impl<'a> ToolService<'a> {
    /// Builds a dispatcher over `store`, appending audit lines to `audit_path`.
    #[must_use]
    pub fn new(store: &'a TaskStore, audit_path: impl Into<PathBuf>) -> Self {
        Self {
            store,
            audit_path: audit_path.into(),
            writer: None,
        }
    }

    /// Enables serialized writes when the app is not holding the vault lock.
    #[must_use]
    pub fn with_writer(mut self, path: &'a Path, provider: &'a dyn KeyProvider) -> Self {
        self.writer = Some((path, provider));
        self
    }

    /// A write tool. While Tally runs it holds the vault lock, so the write
    /// goes to the app over the bridge and lands on its live controller;
    /// with Tally closed this process takes the lock and writes itself.
    fn write_task(
        &self,
        name: &str,
        arguments: &Value,
        context: &ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        arguments_object(arguments)?;
        let (path, provider) = self
            .writer
            .ok_or_else(|| ToolError::new("write support is unavailable"))?;
        let payload = match crate::app_bridge::forward(
            &crate::app_bridge::socket_path(path),
            name,
            arguments,
        ) {
            Some(result) => result?,
            None => Self::write_locked(path, provider, name, arguments)?,
        };
        let mut payload = payload;
        if let Some(object) = payload.as_object_mut() {
            object.insert("generated_at".to_owned(), json!(context.now.to_string()));
        }
        Ok(ToolOutcome {
            payload,
            rows: 1,
            audit_filters: json!({}),
        })
    }

    /// Tally is closed: take the vault lock, load a controller and write.
    fn write_locked(
        path: &Path,
        provider: &dyn KeyProvider,
        name: &str,
        arguments: &Value,
    ) -> Result<Value, ToolError> {
        if !path.is_file() {
            return Err(ToolError::new("vault does not exist"));
        }
        let vault = VaultLock::acquire(path).map_err(|error| {
            ToolError::new(format!(
                "Tally holds the vault but did not answer; reopen Tally and try again: {error}"
            ))
        })?;
        let key = vault
            .resolve_key(provider)
            .map_err(|error| ToolError::new(error.to_string()))?;
        let store = vault
            .open(&key)
            .map_err(|error| ToolError::new(error.to_string()))?;
        let stored_cap = store.get_setting(settings_key())?;
        let seed = ControllerSeed {
            tasks: store.all()?,
            projects: store.all_projects()?,
            sections: store.all_sections()?,
            persons: store.all_persons()?,
            blocks: store.all_blocks()?,
            held: store.held_items()?,
            cap: parse_stored_cap(stored_cap.as_deref()),
            cap_persisted: stored_cap.is_some(),
            // MCP never reads calendar events, so it needs no preferences.
            calendar_prefs: tally_core::CalendarPrefs::default(),
            undo_entries: store.undo_entries(UNDO_LIMIT)?,
            templates: store.day_templates()?,
        };
        let mut controller = Controller::new(seed, store, Box::new(SystemClock));
        crate::writes::apply_write(&mut controller, name, arguments)
    }

    /// Runs one tool and returns its payload and audit metadata.
    ///
    /// # Errors
    ///
    /// Returns [`ToolError`] when the arguments are malformed, the tool is
    /// unknown, or the vault cannot be read.
    pub fn invoke(
        &self,
        name: &str,
        arguments: &Value,
        context: &ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        match name {
            name if crate::writes::is_write_tool(name) => self.write_task(name, arguments, context),
            "day_plan" => self.day_plan(arguments, context),
            "list_tasks" => self.list_tasks(arguments, context),
            "get_task" => self.get_task(arguments, context),
            "search_tasks" => self.search_tasks(arguments, context),
            "day_report" => self.day_report(arguments, context),
            "waiting_report" => self.waiting_report(arguments, context),
            "project_health" => self.project_health(arguments, context),
            "completion_history" => self.completion_history(arguments, context),
            "diagnostics" => self.diagnostics(arguments, context),
            other => Err(ToolError::new(format!("unknown tool: {other}"))),
        }
    }

    /// Runs one tool and wraps the result the way MCP's `tools/call` expects.
    ///
    /// A malformed request becomes `isError: true` with a message; it never
    /// panics. One audit line is appended for every call, including failures.
    #[must_use]
    pub fn call(&self, name: &str, arguments: &Value, context: &ToolContext) -> Value {
        let outcome = self.invoke(name, arguments, context);
        let (filters, rows) = outcome.as_ref().map_or_else(
            |_| (audit_filters(name, arguments), 0),
            |outcome| (outcome.audit_filters.clone(), outcome.rows),
        );
        let audit_tool = if is_known_tool(name) {
            name
        } else {
            "unknown_tool"
        };
        let audit = self.append_audit(audit_tool, &filters, rows, context);
        match outcome {
            Ok(outcome) => match audit {
                Ok(()) => tool_success(&outcome.payload),
                Err(error) if crate::writes::is_write_tool(name) => {
                    eprintln!("tally-mcp: audit failed after a successful write: {error}");
                    tool_success(&outcome.payload)
                }
                Err(error) => tool_failure(error.message()),
            },
            Err(error) => {
                // The caller needs the argument error even if the audit trail
                // also failed; the next call will retry the audit append.
                let _ = audit;
                tool_failure(error.message())
            }
        }
    }

    fn append_audit(
        &self,
        tool: &str,
        filters: &Value,
        rows: usize,
        context: &ToolContext,
    ) -> Result<(), ToolError> {
        if let Some(parent) = self.audit_path.parent()
            && !parent.as_os_str().is_empty()
        {
            ensure_private_directory(parent)?;
        }
        let line = serde_json::to_string(&json!({
            "at": context.now.to_string(),
            "tool": tool,
            "filters": filters,
            "rows": rows,
        }))
        .map_err(|error| ToolError::new(format!("could not encode the audit line: {error}")))?;
        let mut file = open_private_audit(&self.audit_path)?;
        writeln!(file, "{line}")
            .map_err(|error| ToolError::new(format!("could not append the audit line: {error}")))
    }

    /// The plan for one day: its blocks with the tasks planned into each,
    /// and the active tasks no block holds yet. A today-or-later day that
    /// has no blocks lists its weekday template's slots instead; `plan_task`
    /// with that date and a slot's start creates the day's blocks.
    fn day_plan(&self, arguments: &Value, context: &ToolContext) -> Result<ToolOutcome, ToolError> {
        let object = arguments_object(arguments)?;
        reject_unknown_keys(object, &["date", "limit"])?;
        let date = optional_date(object, "date")?.unwrap_or(context.today);
        let limit = parse_limit(object)?;
        let tasks = self.store.all()?;
        let held: HashSet<TaskId> = self
            .store
            .held_items()?
            .into_iter()
            .map(|item| item.task_id)
            .collect();
        let blocks: Vec<Block> = self
            .store
            .all_blocks()?
            .into_iter()
            .filter(|block| block.date == date)
            .collect();
        let clock = |minute: u16| format!("{:02}:{:02}", minute / 60, minute % 60);
        let block_rows: Vec<Value> = blocks
            .iter()
            .map(|block| {
                let planned: Vec<&Task> = tasks
                    .iter()
                    .filter(|task| !task.is_terminal() && task.block_id == Some(block.id))
                    .collect();
                let used: u32 = planned.iter().map(|task| estimate_of(task)).sum();
                json!({
                    "block_id": block.id.to_string(),
                    "start": clock(block.start_min),
                    "end": clock(block.end_min),
                    "kind": block_kind_name(block.kind),
                    "flexible": matches!(block.flexibility, tally_core::Flexibility::Flexible),
                    "planned_min": used,
                    "capacity_min": block.duration_min(),
                    "tasks": planned.iter().map(|task| json!({
                        "id": task.id.to_string(),
                        "title": task.title,
                        "minutes": estimate_of(task),
                        "kind": kind_name(task.kind),
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        let template_slots = if blocks.is_empty() && date >= context.today {
            self.template_slots(date)
        } else {
            Vec::new()
        };
        // The planner's candidates (`Controller::planning_candidates`):
        // active, in no block, not held, and visible, so upcoming recurring
        // copies stay out as they do in the app.
        let not_planned: Vec<&Task> = tasks
            .iter()
            .filter(|task| {
                task.state == State::Active
                    && task.block_id.is_none()
                    && !held.contains(&task.id)
                    && task.is_visible(context.now, context.today)
            })
            .collect();
        let total_not_planned = not_planned.len();
        let not_planned: Vec<Value> = not_planned
            .iter()
            .take(limit)
            .map(|task| {
                json!({
                    "id": task.id.to_string(),
                    "title": task.title,
                    "minutes": estimate_of(task),
                    "kind": kind_name(task.kind),
                    "priority": task.priority as u8,
                    "due_on": task.due_on.map(|d| d.to_string()),
                    "deadline_on": task.deadline_on.map(|d| d.to_string()),
                })
            })
            .collect();
        let rows = block_rows.len() + not_planned.len();
        let filters = json!({ "date": date.to_string(), "limit": limit });
        Ok(ToolOutcome {
            payload: json!({
                "generated_at": context.now.to_string(),
                "filters": filters,
                "date": date.to_string(),
                "blocks": block_rows,
                "template_slots": template_slots,
                "not_planned_total": total_not_planned,
                "not_planned": not_planned,
            }),
            rows,
            audit_filters: filters,
        })
    }

    /// The weekday template's slots for `date`; a vault that never saved a
    /// template uses the built-in one, as the controller does.
    fn template_slots(&self, date: LocalDate) -> Vec<Value> {
        let clock = |minute: u16| format!("{:02}:{:02}", minute / 60, minute % 60);
        let slots = self
            .store
            .day_templates()
            .unwrap_or_default()
            .into_iter()
            .find(|(weekday, _)| *weekday == date.weekday())
            .map_or_else(
                || tally_core::default_template(date.weekday()),
                |(_, slots)| slots,
            );
        slots
            .iter()
            .map(|slot| {
                json!({
                    "start": clock(slot.start_min),
                    "end": clock(slot.end_min),
                    "kind": block_kind_name(slot.kind),
                    "flexible": matches!(slot.flexibility, tally_core::Flexibility::Flexible),
                })
            })
            .collect()
    }

    fn list_tasks(
        &self,
        arguments: &Value,
        context: &ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let object = arguments_object(arguments)?;
        let query = ListQuery::parse(object)?;
        let tasks = self.store.all()?;
        let matching: Vec<&Task> = tasks
            .iter()
            .filter(|task| query.matches(task, context.now, context.today))
            .collect();
        let total = matching.len();
        let page: Vec<Value> = matching
            .iter()
            .skip(query.offset)
            .take(query.limit)
            .map(|task| task_summary(task))
            .collect();
        let rows = page.len();
        let filters = query.filters_json();
        Ok(ToolOutcome {
            payload: json!({
                "generated_at": context.now.to_string(),
                "filters": filters,
                "total": total,
                "count": rows,
                "offset": query.offset,
                "limit": query.limit,
                "tasks": page,
            }),
            rows,
            audit_filters: filters,
        })
    }

    fn get_task(&self, arguments: &Value, context: &ToolContext) -> Result<ToolOutcome, ToolError> {
        let object = arguments_object(arguments)?;
        reject_unknown_keys(object, &["id", "include_notes"])?;
        let id: TaskId = required_id(object, "id")?;
        let include_notes = optional_bool(object, "include_notes")?;
        let filters = json!({ "id": id.to_string(), "include_notes": include_notes });
        let task = self
            .store
            .get(&id)?
            .ok_or_else(|| ToolError::new(format!("task not found: {id}")))?;
        Ok(ToolOutcome {
            payload: json!({
                "generated_at": context.now.to_string(),
                "filters": filters,
                "task": task_full(&task, include_notes),
            }),
            rows: 1,
            audit_filters: filters,
        })
    }

    fn search_tasks(
        &self,
        arguments: &Value,
        context: &ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let object = arguments_object(arguments)?;
        reject_unknown_keys(object, &["query", "limit"])?;
        let query = optional_str(object, "query")?
            .map(str::trim)
            .filter(|query| !query.is_empty())
            .ok_or_else(|| ToolError::new("query is required and must not be empty"))?;
        let limit = parse_limit(object)?;
        let needle = query.to_lowercase();
        let tasks = self.store.all()?;
        let matches: Vec<Value> = tasks
            .iter()
            .filter(|task| tally_core::search::matches_text(task, &needle))
            .take(limit)
            .map(|task| {
                json!({
                    "id": task.id.to_string(),
                    "title": task.title,
                    "state": state_name(task.state),
                    "project_id": task.project_id.map(|id| id.to_string()),
                })
            })
            .collect();
        let rows = matches.len();
        let filters = json!({ "query": query, "limit": limit });
        let audit = json!({ "query_length": query.chars().count(), "limit": limit });
        Ok(ToolOutcome {
            payload: json!({
                "generated_at": context.now.to_string(),
                "filters": filters,
                "count": rows,
                "limit": limit,
                "matches": matches,
            }),
            rows,
            audit_filters: audit,
        })
    }

    fn day_report(
        &self,
        arguments: &Value,
        context: &ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let (from, to) = required_range(arguments)?;
        let tasks = self.store.all()?;
        let blocks = self.store.all_blocks()?;
        let events = self.store.events()?;
        let planned = planned_totals(&blocks, from, to);

        let mut snoozed = 0_usize;
        let mut held_resolved = 0_usize;
        for event in &events {
            if !context.in_range(event.at, from, to) {
                continue;
            }
            match event.kind {
                EventKind::Snoozed => snoozed += 1,
                EventKind::HeldResolved => held_resolved += 1,
                _ => {}
            }
        }
        // Terminal counts read current rows, not events: undo restores the row
        // (clearing completed_at/dropped_at) while the historical event remains,
        // so event counts would keep reporting an undone completion.
        let completed = tasks
            .iter()
            .filter(|task| {
                task.completed_at
                    .is_some_and(|at| context.in_range(at, from, to))
            })
            .count();
        let dropped = tasks
            .iter()
            .filter(|task| {
                task.dropped_at
                    .is_some_and(|at| context.in_range(at, from, to))
            })
            .count();

        let carryover = carryover_count(&events, &tasks, context, from, to);
        let wip_peak = wip_peak(&events, &tasks, context, from, to);

        let filters = json!({ "from": from.to_string(), "to": to.to_string() });
        Ok(ToolOutcome {
            payload: json!({
                "generated_at": context.now.to_string(),
                "filters": filters,
                "planned_minutes": planned.to_json(),
                "counts": {
                    "completed": completed,
                    "dropped": dropped,
                    "snoozed": snoozed,
                    "held_resolved": held_resolved,
                },
                "wip_peak": wip_peak,
                "carryover": carryover,
            }),
            rows: 1,
            audit_filters: filters,
        })
    }

    fn waiting_report(
        &self,
        arguments: &Value,
        context: &ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let object = arguments_object(arguments)?;
        reject_unknown_keys(object, &[])?;
        let tasks = self.store.all()?;
        let persons = self.store.all_persons()?;
        let names: HashMap<PersonId, String> = persons
            .into_iter()
            .map(|person| (person.id, person.name))
            .collect();

        let mut groups: BTreeMap<String, PersonGroup> = BTreeMap::new();
        let mut items: Vec<(Option<LocalDate>, TaskId, Value)> = Vec::new();
        for task in tasks.iter().filter(|task| task.state == State::Waiting) {
            let Some(person_id) = task.assignee_id else {
                continue;
            };
            let person_name = names
                .get(&person_id)
                .cloned()
                .unwrap_or_else(|| "unknown".to_owned());
            let days_waiting = task
                .delegated_at
                .map(|at| context.days_waiting(context.date_of(at)));
            let group = groups
                .entry(person_id.to_string())
                .or_insert_with(|| PersonGroup::new(person_id.to_string(), person_name.clone()));
            group.count += 1;
            if let Some(chase) = task.chase_on {
                if chase < context.today {
                    group.overdue += 1;
                } else if chase == context.today {
                    group.due_today += 1;
                }
                group.due_count = group.due_today + group.overdue;
                group.oldest_chase = Some(group.oldest_chase.map_or(chase, |old| old.min(chase)));
            }
            items.push((
                task.chase_on,
                task.id,
                json!({
                    "id": task.id.to_string(),
                    "title": task.title,
                    "person_id": person_id.to_string(),
                    "person_name": person_name,
                    "chase_on": task.chase_on.map(|date| date.to_string()),
                    "days_waiting": days_waiting,
                }),
            ));
        }
        items.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
        let truncated = items.len() > REPORT_ROW_CAP;
        items.truncate(REPORT_ROW_CAP);

        let mut by_person: Vec<PersonGroup> = groups.into_values().collect();
        by_person.sort_by(|left, right| {
            left.name
                .to_lowercase()
                .cmp(&right.name.to_lowercase())
                .then_with(|| left.id.cmp(&right.id))
        });
        let rows = items.len();
        let person_rows: Vec<Value> = by_person
            .iter()
            .map(|group| {
                json!({
                    "person_id": group.id,
                    "person_name": group.name,
                    "count": group.count,
                    "due_count": group.due_count,
                    "due_today": group.due_today,
                    "overdue": group.overdue,
                    "oldest_chase": group.oldest_chase.map(|date| date.to_string()),
                })
            })
            .collect();
        let item_rows: Vec<Value> = items.into_iter().map(|(_, _, item)| item).collect();
        let filters = json!({});
        Ok(ToolOutcome {
            payload: json!({
                "generated_at": context.now.to_string(),
                "filters": filters,
                "truncated": truncated,
                "by_person": person_rows,
                "items": item_rows,
            }),
            rows,
            audit_filters: filters,
        })
    }

    fn project_health(
        &self,
        arguments: &Value,
        context: &ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let object = arguments_object(arguments)?;
        reject_unknown_keys(object, &[])?;
        let projects = self.store.all_projects()?;
        let tasks = self.store.all()?;
        let blocks = self.store.all_blocks()?;

        let mut counts: HashMap<ProjectId, HealthCounts> = HashMap::new();
        for task in &tasks {
            let Some(project) = task.project_id else {
                continue;
            };
            let entry = counts.entry(project).or_default();
            match task.state {
                State::Inbox => entry.open += 1,
                State::Active => {
                    entry.open += 1;
                    if task.started_at.is_none() {
                        let age = task.activated_at.unwrap_or(task.created_at);
                        if context.days_waiting(context.date_of(age)) > STALE_ACTIVE_DAYS {
                            entry.stale_active += 1;
                        }
                    }
                }
                State::Waiting => entry.waiting += 1,
                State::Done | State::Dropped => {}
            }
            if !task.state.is_terminal()
                && (task.due_on.is_some_and(|date| date < context.today)
                    || task.deadline_on.is_some_and(|date| date < context.today))
            {
                entry.overdue += 1;
            }
        }

        let mut latest_block: HashMap<ProjectId, LocalDate> = HashMap::new();
        for block in &blocks {
            let Some(project) = block.project_id else {
                continue;
            };
            if block.date > context.today {
                continue;
            }
            let entry = latest_block.entry(project).or_insert(block.date);
            *entry = (*entry).max(block.date);
        }

        let mut rows: Vec<Value> = projects
            .iter()
            .filter(|project| project.archived_at.is_none())
            .map(|project| {
                let counts = counts.get(&project.id).copied().unwrap_or_default();
                let days_since_block = latest_block
                    .get(&project.id)
                    .map(|date| context.days_waiting(*date));
                json!({
                    "project_id": project.id.to_string(),
                    "project_name": project.name,
                    "open": counts.open,
                    "overdue": counts.overdue,
                    "waiting": counts.waiting,
                    "stale_active": counts.stale_active,
                    "days_since_block": days_since_block,
                })
            })
            .collect();
        rows.sort_by(|left, right| {
            let left_name = left
                .get("project_name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let right_name = right
                .get("project_name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            left_name
                .to_lowercase()
                .cmp(&right_name.to_lowercase())
                .then_with(|| order_key(left).cmp(order_key(right)))
        });
        let truncated = rows.len() > REPORT_ROW_CAP;
        rows.truncate(REPORT_ROW_CAP);
        let rows_count = rows.len();
        let filters = json!({});
        Ok(ToolOutcome {
            payload: json!({
                "generated_at": context.now.to_string(),
                "filters": filters,
                "truncated": truncated,
                "projects": rows,
            }),
            rows: rows_count,
            audit_filters: filters,
        })
    }

    fn completion_history(
        &self,
        arguments: &Value,
        context: &ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let (from, to) = required_range(arguments)?;
        let tasks = self.store.all()?;

        let mut days: BTreeMap<LocalDate, DayCounts> = BTreeMap::new();
        let mut date = from;
        loop {
            days.insert(date, DayCounts::default());
            if date == to {
                break;
            }
            date = date.saturating_add(1.days());
        }
        // Counts come from current rows, so an undone completion removes its
        // own day's completed count even though the historical event remains.
        for task in &tasks {
            let created = context.date_of(task.created_at);
            if created >= from && created <= to {
                days.entry(created).or_default().created += 1;
            }
            if let Some(completed) = task.completed_at {
                let day = context.date_of(completed);
                if day >= from && day <= to {
                    days.entry(day).or_default().completed += 1;
                }
            }
            if let Some(dropped) = task.dropped_at {
                let day = context.date_of(dropped);
                if day >= from && day <= to {
                    days.entry(day).or_default().dropped += 1;
                }
            }
        }

        let mut created_total = 0_usize;
        let mut completed_total = 0_usize;
        let mut dropped_total = 0_usize;
        // `reopened` is deliberately absent: the domain has no reopen command
        // or event yet, so inventing a count would be a lie. See the v4 ledger
        // ruling R10 for the deferral.
        let rows: Vec<Value> = days
            .iter()
            .map(|(date, counts)| {
                created_total += counts.created;
                completed_total += counts.completed;
                dropped_total += counts.dropped;
                json!({
                    "date": date.to_string(),
                    "created": counts.created,
                    "completed": counts.completed,
                    "dropped": counts.dropped,
                })
            })
            .collect();
        let rows_count = rows.len();
        let filters = json!({ "from": from.to_string(), "to": to.to_string() });
        Ok(ToolOutcome {
            payload: json!({
                "generated_at": context.now.to_string(),
                "filters": filters,
                "dates": rows,
                "totals": {
                    "created": created_total,
                    "completed": completed_total,
                    "dropped": dropped_total,
                },
            }),
            rows: rows_count,
            audit_filters: filters,
        })
    }

    fn diagnostics(
        &self,
        arguments: &Value,
        context: &ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let (from, to) = required_range(arguments)?;
        let tasks = self.store.all()?;
        let blocks = self.store.all_blocks()?;
        let events = self.store.events()?;
        let planned = planned_totals(&blocks, from, to);
        let measured = estimate_actual(&tasks, context, from, to);
        let counts = diagnostic_counts(&events, context, from, to);
        let latencies = follow_up_latencies(&events, &tasks, context, from, to);
        let survival = plan_survival(&blocks, &events, context, from, to);

        let total_planned = planned.total;
        let filters = json!({ "from": from.to_string(), "to": to.to_string() });
        Ok(ToolOutcome {
            payload: json!({
                "generated_at": context.now.to_string(),
                "filters": filters,
                "planned": {
                    "total_min": total_planned,
                    "deep_min": planned.deep,
                    "reactive_min": planned.reactive,
                    "admin_min": planned.admin,
                    "deep_share": optional_ratio(planned.deep, total_planned),
                    "reactive_share": optional_ratio(planned.reactive, total_planned),
                    "admin_share": optional_ratio(planned.admin, total_planned),
                },
                "estimate_vs_actual": {
                    "tasks": measured.tasks,
                    "estimate_min": measured.estimate_min,
                    "actual_min": round1(measured.actual_min()),
                    "variance_min": round1(measured.actual_min() - measured.estimate_as_float()),
                },
                "plan_survival": survival,
                "interruptions": {
                    "held_arrived": counts.held_arrived,
                    "held_resolved": counts.held_resolved,
                    "defer": counts.defer,
                    "swap": counts.swap,
                    "dismiss": counts.dismiss,
                },
                "follow_up": {
                    "tasks": latencies.len(),
                    "median_days": median(&latencies).map_or(Value::Null, |days| json!(round2(days))),
                },
            }),
            rows: 1,
            audit_filters: filters,
        })
    }
}

/// A parsed, validated `list_tasks` filter set.
#[derive(Debug, Clone)]
struct ListQuery {
    state: Option<State>,
    project_id: Option<ProjectId>,
    person_id: Option<PersonId>,
    priority: Option<Priority>,
    kind: Option<Kind>,
    from: Option<LocalDate>,
    to: Option<LocalDate>,
    include_snoozed: bool,
    limit: usize,
    offset: usize,
}

impl ListQuery {
    fn parse(object: &Map<String, Value>) -> Result<Self, ToolError> {
        reject_unknown_keys(
            object,
            &[
                "state",
                "project_id",
                "person_id",
                "priority",
                "kind",
                "from",
                "to",
                "include_snoozed",
                "limit",
                "offset",
            ],
        )?;
        let from = optional_date(object, "from")?;
        let to = optional_date(object, "to")?;
        if let (Some(from), Some(to)) = (from, to) {
            validate_range(from, to)?;
        }
        let state = optional_str(object, "state")?
            .map(|text| {
                parse_state(text).ok_or_else(|| {
                    ToolError::new("state must be inbox, active, waiting, done, or dropped")
                })
            })
            .transpose()?;
        let kind = optional_str(object, "kind")?
            .map(|text| {
                parse_kind(text)
                    .ok_or_else(|| ToolError::new("kind must be deep, reactive, or admin"))
            })
            .transpose()?;
        let priority = optional_u64(object, "priority")?
            .map(|value| {
                u8::try_from(value)
                    .ok()
                    .and_then(Priority::from_u8)
                    .ok_or_else(|| ToolError::new("priority must be an integer from 1 to 4"))
            })
            .transpose()?;
        Ok(Self {
            state,
            project_id: optional_id(object, "project_id")?,
            person_id: optional_id(object, "person_id")?,
            priority,
            kind,
            from,
            to,
            include_snoozed: optional_bool(object, "include_snoozed")?,
            limit: parse_limit(object)?,
            offset: parse_offset(object)?,
        })
    }

    fn matches(&self, task: &Task, now: Timestamp, today: LocalDate) -> bool {
        // Upcoming recurring copies are hidden alongside future snoozes.
        if !self.include_snoozed && !task.is_visible(now, today) {
            return false;
        }
        if self.state.is_some_and(|state| task.state != state) {
            return false;
        }
        if self
            .project_id
            .is_some_and(|id| task.project_id != Some(id))
        {
            return false;
        }
        if self
            .person_id
            .is_some_and(|id| task.assignee_id != Some(id))
        {
            return false;
        }
        if self
            .priority
            .is_some_and(|priority| task.priority != priority)
        {
            return false;
        }
        if self.kind.is_some_and(|kind| task.kind != kind) {
            return false;
        }
        if self.from.is_some() || self.to.is_some() {
            let in_dates = |date: Option<LocalDate>| {
                date.is_some_and(|date| {
                    self.from.is_none_or(|from| date >= from) && self.to.is_none_or(|to| date <= to)
                })
            };
            if !in_dates(task.due_on) && !in_dates(task.deadline_on) {
                return false;
            }
        }
        true
    }

    fn filters_json(&self) -> Value {
        json!({
            "state": self.state.map(state_name),
            "project_id": self.project_id.map(|id| id.to_string()),
            "person_id": self.person_id.map(|id| id.to_string()),
            "priority": self.priority.map(Priority::as_u8),
            "kind": self.kind.map(kind_name),
            "from": self.from.map(|date| date.to_string()),
            "to": self.to.map(|date| date.to_string()),
            "include_snoozed": self.include_snoozed,
            "limit": self.limit,
            "offset": self.offset,
        })
    }
}

/// Planned minutes from the block rows in one date range.
///
/// Completion, dropping, delegation, and rollover clear `Task::block_id`, so
/// task placement cannot describe a past day. The block row keeps its
/// duration, kind, and project and is the historical source of truth.
#[derive(Debug, Default)]
struct PlannedTotals {
    total: u32,
    deep: u32,
    reactive: u32,
    admin: u32,
    by_project: BTreeMap<Option<String>, u32>,
}

impl PlannedTotals {
    fn add(&mut self, kind: BlockKind, project: Option<ProjectId>, minutes: u32) {
        self.total = self.total.saturating_add(minutes);
        match kind {
            BlockKind::Deep => self.deep = self.deep.saturating_add(minutes),
            BlockKind::Reactive => self.reactive = self.reactive.saturating_add(minutes),
            BlockKind::Admin => self.admin = self.admin.saturating_add(minutes),
        }
        let entry = self
            .by_project
            .entry(project.map(|id| id.to_string()))
            .or_insert(0);
        *entry = entry.saturating_add(minutes);
    }

    fn to_json(&self) -> Value {
        let mut projects: Vec<(Option<String>, u32)> = self
            .by_project
            .iter()
            .map(|(project, minutes)| (project.clone(), *minutes))
            .collect();
        projects.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
        let by_project: Vec<Value> = projects
            .into_iter()
            .map(|(project, minutes)| json!({ "project_id": project, "minutes": minutes }))
            .collect();
        json!({
            "total": self.total,
            "by_kind": {
                "deep": self.deep,
                "reactive": self.reactive,
                "admin": self.admin,
            },
            "by_project": by_project,
        })
    }
}

/// Open, overdue, waiting, and stale counts for one project.
#[derive(Debug, Clone, Copy, Default)]
struct HealthCounts {
    open: usize,
    overdue: usize,
    waiting: usize,
    stale_active: usize,
}

/// Waiting tasks for one person.
#[derive(Debug)]
struct PersonGroup {
    id: String,
    name: String,
    count: usize,
    due_count: usize,
    due_today: usize,
    overdue: usize,
    oldest_chase: Option<LocalDate>,
}

impl PersonGroup {
    const fn new(id: String, name: String) -> Self {
        Self {
            id,
            name,
            count: 0,
            due_count: 0,
            due_today: 0,
            overdue: 0,
            oldest_chase: None,
        }
    }
}

/// One local day's creation and terminal counts.
#[derive(Debug, Clone, Copy, Default)]
struct DayCounts {
    created: usize,
    completed: usize,
    dropped: usize,
}

/// Estimate versus measured minutes for work completed in a range.
#[derive(Debug, Default)]
struct EstimateActual {
    tasks: usize,
    estimate_min: u64,
    actual_seconds: i64,
}

impl EstimateActual {
    fn actual_min(&self) -> f64 {
        f64::from(i32::try_from(self.actual_seconds).unwrap_or(i32::MAX)) / 60.0
    }

    fn estimate_as_float(&self) -> f64 {
        f64::from(u32::try_from(self.estimate_min).unwrap_or(u32::MAX))
    }
}

/// Event counts that feed `diagnostics`.
#[derive(Debug, Default)]
struct DiagnosticCounts {
    held_arrived: u32,
    held_resolved: u32,
    defer: u32,
    swap: u32,
    dismiss: u32,
}

fn estimate_actual(
    tasks: &[Task],
    context: &ToolContext,
    from: LocalDate,
    to: LocalDate,
) -> EstimateActual {
    let mut measured = EstimateActual::default();
    for task in tasks {
        let (Some(started), Some(completed)) = (task.started_at, task.completed_at) else {
            continue;
        };
        if !context.in_range(completed, from, to) {
            continue;
        }
        measured.tasks += 1;
        measured.estimate_min += u64::from(estimate_of(task));
        measured.actual_seconds += (completed - started).as_secs().max(0);
    }
    measured
}

fn diagnostic_counts(
    events: &[Event],
    context: &ToolContext,
    from: LocalDate,
    to: LocalDate,
) -> DiagnosticCounts {
    let mut counts = DiagnosticCounts::default();
    for event in events {
        if !context.in_range(event.at, from, to) {
            continue;
        }
        match event.kind {
            EventKind::HeldArrived => counts.held_arrived += 1,
            EventKind::HeldResolved => {
                counts.held_resolved += 1;
                match held_action(event) {
                    Some("defer") => counts.defer += 1,
                    Some("swap") => counts.swap += 1,
                    Some("dismiss") => counts.dismiss += 1,
                    _ => {}
                }
            }
            _ => {}
        }
    }
    counts
}

fn follow_up_latencies(
    events: &[Event],
    tasks: &[Task],
    context: &ToolContext,
    from: LocalDate,
    to: LocalDate,
) -> Vec<f64> {
    let mut delegated: HashMap<TaskId, Vec<Timestamp>> = HashMap::new();
    let mut resumed: HashMap<TaskId, Vec<Timestamp>> = HashMap::new();
    let mut completions: HashMap<TaskId, Vec<Timestamp>> = HashMap::new();
    for event in events {
        let Some(task) = event.task_id else {
            continue;
        };
        match event.kind {
            EventKind::Delegated => delegated.entry(task).or_default().push(event.at),
            EventKind::Resumed => resumed.entry(task).or_default().push(event.at),
            EventKind::Completed => completions.entry(task).or_default().push(event.at),
            _ => {}
        }
    }

    let mut latencies = Vec::new();
    let mut counted: HashSet<TaskId> = HashSet::new();
    for task in tasks {
        let (Some(delegated_at), Some(completed)) = (task.delegated_at, task.completed_at) else {
            continue;
        };
        if !context.in_range(completed, from, to) {
            continue;
        }
        if has_resume_between(resumed.get(&task.id), delegated_at, completed) {
            continue;
        }
        counted.insert(task.id);
        latencies.push(days_between(delegated_at, completed));
    }

    for (task, completed_ats) in &completions {
        if counted.contains(task) {
            continue;
        }
        let Some(delegated_ats) = delegated.get(task) else {
            continue;
        };
        for completed in completed_ats {
            if !context.in_range(*completed, from, to) {
                continue;
            }
            let Some(delegated) = delegated_ats
                .iter()
                .filter(|delegated| *delegated <= completed)
                .max()
            else {
                continue;
            };
            if has_resume_between(resumed.get(task), *delegated, *completed) {
                continue;
            }
            latencies.push(days_between(*delegated, *completed));
        }
    }
    latencies.sort_by(f64::total_cmp);
    latencies
}

/// Returns whether a resume falls inside a delegation→completion pair.
///
/// A resumed task left waiting work behind, so pairing across the resume would
/// measure two separate spells as one follow-up.
fn has_resume_between(
    resumed: Option<&Vec<Timestamp>>,
    delegated: Timestamp,
    completed: Timestamp,
) -> bool {
    resumed.is_some_and(|times| {
        times
            .iter()
            .any(|resumed| *resumed > delegated && *resumed <= completed)
    })
}

/// Returns block-based plan survival for the range.
///
/// Every block row dated in range is a plan. A distinct in-range block named by
/// a `BlockMoved` event is a change; moved ids for deleted or out-of-range
/// blocks are ignored so they cannot lower survival. Automatic reflow counts as
/// a change because it writes the same event. `survival` is
/// `1 - moved / total`, or null when the range has no blocks.
fn plan_survival(
    blocks: &[Block],
    events: &[Event],
    context: &ToolContext,
    from: LocalDate,
    to: LocalDate,
) -> Value {
    let in_range: BTreeSet<BlockId> = blocks
        .iter()
        .filter(|block| block.date >= from && block.date <= to)
        .map(|block| block.id)
        .collect();
    let total = in_range.len();
    let mut moved: BTreeSet<BlockId> = BTreeSet::new();
    for event in events {
        if event.kind != EventKind::BlockMoved || !context.in_range(event.at, from, to) {
            continue;
        }
        let id = event
            .after
            .as_ref()
            .and_then(|value| value.get("id"))
            .and_then(Value::as_str)
            .or_else(|| {
                event
                    .before
                    .as_ref()
                    .and_then(|value| value.get("id"))
                    .and_then(Value::as_str)
            })
            .and_then(|text| text.parse::<BlockId>().ok());
        if let Some(id) = id
            && in_range.contains(&id)
        {
            moved.insert(id);
        }
    }
    let moved = moved.len();
    let survival = if total == 0 {
        Value::Null
    } else {
        let unchanged = total.saturating_sub(moved.min(total));
        json!(round4(
            f64::from(u32::try_from(unchanged).unwrap_or(u32::MAX))
                / f64::from(u32::try_from(total).unwrap_or(u32::MAX))
        ))
    };
    json!({
        "blocks": total,
        "blocks_moved": moved,
        "survival": survival,
    })
}

/// Returns fractional days between two instants, never negative.
fn days_between(earlier: Timestamp, later: Timestamp) -> f64 {
    let seconds = (later - earlier).as_secs().max(0);
    f64::from(i32::try_from(seconds).unwrap_or(i32::MAX)) / 86_400.0
}

/// Returns the MCP tool definitions advertised by `tools/list`.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "the complete tool catalog is kept together"
)]
pub fn definitions() -> Vec<Value> {
    let mut tools = vec![
        tool_definition(
            "list_tasks",
            "List tasks with optional filters. Titles are returned but notes never are.",
            &json!({
                "type": "object",
                "properties": {
                    "state": { "type": "string", "enum": ["inbox", "active", "waiting", "done", "dropped"] },
                    "project_id": { "type": "string", "description": "Project ULID." },
                    "person_id": { "type": "string", "description": "Assignee ULID." },
                    "priority": { "type": "integer", "minimum": 1, "maximum": 4 },
                    "kind": { "type": "string", "enum": ["deep", "reactive", "admin"] },
                    "from": { "type": "string", "format": "date", "description": "Inclusive lower bound on due_on or deadline_on." },
                    "to": { "type": "string", "format": "date", "description": "Inclusive upper bound on due_on or deadline_on." },
                    "include_snoozed": { "type": "boolean", "default": false, "description": "Include tasks snoozed into the future. False mirrors the app's list." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": MAX_LIMIT, "default": DEFAULT_LIMIT },
                    "offset": { "type": "integer", "minimum": 0, "default": 0 }
                },
                "additionalProperties": false
            }),
        ),
        tool_definition(
            "get_task",
            "Return one task in full. Notes are omitted unless include_notes is true.",
            &json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Task ULID." },
                    "include_notes": { "type": "boolean", "default": false }
                },
                "required": ["id"],
                "additionalProperties": false
            }),
        ),
        tool_definition(
            "search_tasks",
            "Case-insensitive search over task titles and notes. Matches return id, title, state and project id; note text is never returned.",
            &json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "minLength": 1 },
                    "limit": { "type": "integer", "minimum": 1, "maximum": MAX_LIMIT, "default": DEFAULT_LIMIT }
                },
                "required": ["query"],
                "additionalProperties": false
            }),
        ),
        tool_definition(
            "day_report",
            "Historical planned minutes from block rows, completion counts, WIP peak, and event-derived carryover for a date range.",
            &range_schema(),
        ),
        tool_definition(
            "waiting_report",
            "Waiting-on ageing by person (due today and overdue), with each waiting task and days waited.",
            &empty_schema(),
        ),
        tool_definition(
            "project_health",
            "Open, overdue, waiting, and stale-active counts plus days since each project's latest block.",
            &empty_schema(),
        ),
        tool_definition(
            "completion_history",
            "Created, completed, and dropped counts for every local date in a range. Reopened is not tracked yet.",
            &range_schema(),
        ),
        tool_definition(
            "day_plan",
            "One day's plan: its blocks (id, start, end, kind, flexible, planned and capacity minutes, planned tasks) and the active tasks not in any block yet. A today-or-later day without blocks lists its template_slots; plan_task with that date and a slot's start creates them.",
            &json!({
                "type": "object",
                "properties": {
                    "date": { "type": "string", "format": "date", "description": "YYYY-MM-DD; defaults to today." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": MAX_LIMIT, "default": DEFAULT_LIMIT, "description": "Cap on not_planned rows." }
                },
                "additionalProperties": false
            }),
        ),
        tool_definition(
            "diagnostics",
            "Deep/reactive/admin planned shares, estimate versus actual, block-based plan survival (automatic reflow counts as change), raw interruption counts, and follow-up latency.",
            &range_schema(),
        ),
    ];
    for (name, description, schema) in [
        (
            "create_task",
            "Capture a task.",
            json!({"type":"object","properties":{"text":{"type":"string"},"repeat":{"type":"string","description":"Repeat rule, such as \"every day\", \"every 3 days\", \"every fri\", \"every 2 weeks on mon thu\" or \"monthly on the 15th\"."},"repeat_block":repeat_block_schema()},"required":["text"],"additionalProperties":false}),
        ),
        (
            "update_task",
            "Edit task fields; omitted fields stay unchanged, null clears optional fields.",
            json!({"type":"object","properties":{"id":{"type":"string"},"title":{"type":"string"},"notes":{"type":["string","null"]},"due_on":{"type":["string","null"]},"deadline_on":{"type":["string","null"]},"priority":{"type":"integer","minimum":1,"maximum":4},"project_id":{"type":["string","null"]},"section_id":{"type":["string","null"]},"repeat":{"type":["string","null"],"description":"Repeat rule; null stops the series (clear due_on in the same call to drop the date too)."},"repeat_block":repeat_block_schema()},"required":["id"],"additionalProperties":false}),
        ),
        (
            "complete_task",
            "Complete a task.",
            json!({"type":"object","properties":{"id":{"type":"string"}},"required":["id"],"additionalProperties":false}),
        ),
        (
            "drop_task",
            "Drop a task.",
            json!({"type":"object","properties":{"id":{"type":"string"}},"required":["id"],"additionalProperties":false}),
        ),
        (
            "accept_task",
            "Accept an inbox task.",
            json!({"type":"object","properties":{"id":{"type":"string"}},"required":["id"],"additionalProperties":false}),
        ),
        (
            "start_task",
            "Start a task.",
            json!({"type":"object","properties":{"id":{"type":"string"}},"required":["id"],"additionalProperties":false}),
        ),
        (
            "resume_task",
            "Resume a waiting task.",
            json!({"type":"object","properties":{"id":{"type":"string"}},"required":["id"],"additionalProperties":false}),
        ),
        (
            "plan_task",
            "Plan a task into a block: pass block_id (from day_plan), or date plus the block's start (HH:MM). Refused when the block is full, committed to another kind of work, or in the past. An inbox task is accepted too.",
            json!({"type":"object","properties":{"id":{"type":"string"},"block_id":{"type":"string"},"date":{"type":"string","format":"date"},"start":{"type":"string","description":"HH:MM"}},"required":["id"],"additionalProperties":false}),
        ),
        (
            "unplan_task",
            "Take a task out of its block.",
            json!({"type":"object","properties":{"id":{"type":"string"}},"required":["id"],"additionalProperties":false}),
        ),
    ] {
        tools.push(json!({"name":name,"description":description,"inputSchema":schema,"annotations":{"readOnlyHint":false}}));
    }
    tools
}

fn tool_definition(name: &str, description: &str, schema: &Value) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": schema,
        "annotations": { "readOnlyHint": true },
    })
}

fn range_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "from": { "type": "string", "format": "date" },
            "to": { "type": "string", "format": "date" }
        },
        "required": ["from", "to"],
        "additionalProperties": false
    })
}

fn empty_schema() -> Value {
    json!({
        "type": "object",
        "properties": {},
        "additionalProperties": false
    })
}

fn tool_success(payload: &Value) -> Value {
    let text = serde_json::to_string(payload).unwrap_or_else(|_| String::from("{}"));
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": false,
    })
}

fn tool_failure(message: &str) -> Value {
    json!({
        "content": [{ "type": "text", "text": message }],
        "isError": true,
    })
}

/// Returns validated filters for an audit line, omitting anything free-text.
fn audit_filters(name: &str, arguments: &Value) -> Value {
    let Some(object) = arguments.as_object() else {
        return json!({});
    };
    match name {
        "list_tasks" => {
            let mut filters = Map::new();
            if let Some(state) = optional_str(object, "state").ok().flatten()
                && let Some(state) = parse_state(state)
            {
                filters.insert(String::from("state"), json!(state_name(state)));
            }
            if let Some(kind) = optional_str(object, "kind").ok().flatten()
                && let Some(kind) = parse_kind(kind)
            {
                filters.insert(String::from("kind"), json!(kind_name(kind)));
            }
            if let Some(text) = optional_str(object, "project_id").ok().flatten()
                && text.parse::<ProjectId>().is_ok()
            {
                filters.insert(String::from("project_id"), json!(text));
            }
            if let Some(text) = optional_str(object, "person_id").ok().flatten()
                && text.parse::<PersonId>().is_ok()
            {
                filters.insert(String::from("person_id"), json!(text));
            }
            if let Some(priority) = optional_u64(object, "priority").ok().flatten() {
                filters.insert(String::from("priority"), json!(priority));
            }
            if let Ok(from) = optional_date(object, "from")
                && let Some(from) = from
            {
                filters.insert(String::from("from"), json!(from.to_string()));
            }
            if let Ok(to) = optional_date(object, "to")
                && let Some(to) = to
            {
                filters.insert(String::from("to"), json!(to.to_string()));
            }
            if let Ok(include_snoozed) = optional_bool(object, "include_snoozed") {
                filters.insert(String::from("include_snoozed"), json!(include_snoozed));
            }
            if let Ok(limit) = optional_u64(object, "limit")
                && let Some(limit) = limit
            {
                filters.insert(String::from("limit"), json!(limit));
            }
            if let Ok(offset) = optional_u64(object, "offset")
                && let Some(offset) = offset
            {
                filters.insert(String::from("offset"), json!(offset));
            }
            Value::Object(filters)
        }
        "get_task" => {
            let mut filters = Map::new();
            if let Ok(Some(id)) = optional_id::<TaskId>(object, "id") {
                filters.insert(String::from("id"), json!(id.to_string()));
            }
            if let Ok(include_notes) = optional_bool(object, "include_notes") {
                filters.insert(String::from("include_notes"), json!(include_notes));
            }
            Value::Object(filters)
        }
        "search_tasks" => {
            let mut filters = Map::new();
            if let Ok(Some(query)) = optional_str(object, "query") {
                filters.insert(String::from("query_length"), json!(query.chars().count()));
            }
            if let Ok(limit) = optional_u64(object, "limit")
                && let Some(limit) = limit
            {
                filters.insert(String::from("limit"), json!(limit));
            }
            Value::Object(filters)
        }
        "day_report" | "completion_history" | "diagnostics" => {
            let mut filters = Map::new();
            if let Ok(Some(from)) = optional_date(object, "from") {
                filters.insert(String::from("from"), json!(from.to_string()));
            }
            if let Ok(Some(to)) = optional_date(object, "to") {
                filters.insert(String::from("to"), json!(to.to_string()));
            }
            Value::Object(filters)
        }
        _ => json!({}),
    }
}

pub(crate) fn arguments_object(arguments: &Value) -> Result<&Map<String, Value>, ToolError> {
    arguments
        .as_object()
        .ok_or_else(|| ToolError::new("arguments must be a JSON object"))
}

fn field<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    object.get(key).filter(|value| !value.is_null())
}

pub(crate) fn optional_str<'a>(
    object: &'a Map<String, Value>,
    key: &str,
) -> Result<Option<&'a str>, ToolError> {
    match field(object, key) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.as_str())),
        Some(_) => Err(ToolError::new(format!("{key} must be a string"))),
    }
}

pub(crate) fn optional_u64(
    object: &Map<String, Value>,
    key: &str,
) -> Result<Option<u64>, ToolError> {
    match field(object, key) {
        None => Ok(None),
        Some(Value::Number(number)) => number
            .as_u64()
            .map(Some)
            .ok_or_else(|| ToolError::new(format!("{key} must be a non-negative integer"))),
        Some(_) => Err(ToolError::new(format!(
            "{key} must be a non-negative integer"
        ))),
    }
}

fn optional_bool(object: &Map<String, Value>, key: &str) -> Result<bool, ToolError> {
    match field(object, key) {
        None => Ok(false),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(ToolError::new(format!("{key} must be a boolean"))),
    }
}

pub(crate) fn optional_date(
    object: &Map<String, Value>,
    key: &str,
) -> Result<Option<LocalDate>, ToolError> {
    optional_str(object, key)?.map_or(Ok(None), |text| {
        text.parse()
            .map(Some)
            .map_err(|_| ToolError::new(format!("{key} must be a date in YYYY-MM-DD form")))
    })
}

fn optional_id<T>(object: &Map<String, Value>, key: &str) -> Result<Option<T>, ToolError>
where
    T: FromStr,
{
    optional_str(object, key)?.map_or_else(
        || Ok(None),
        |text| {
            text.parse()
                .map(Some)
                .map_err(|_| ToolError::new(format!("{key} must be a ULID")))
        },
    )
}

pub(crate) fn required_id<T>(object: &Map<String, Value>, key: &str) -> Result<T, ToolError>
where
    T: FromStr,
{
    optional_id(object, key)?.ok_or_else(|| ToolError::new(format!("{key} is required")))
}

fn parse_limit(object: &Map<String, Value>) -> Result<usize, ToolError> {
    match optional_u64(object, "limit")? {
        None => Ok(DEFAULT_LIMIT),
        Some(value) => {
            let limit = usize::try_from(value).map_err(|_| ToolError::new("limit is too large"))?;
            if limit == 0 || limit > MAX_LIMIT {
                return Err(ToolError::new(format!(
                    "limit must be between 1 and {MAX_LIMIT}"
                )));
            }
            Ok(limit)
        }
    }
}

fn parse_offset(object: &Map<String, Value>) -> Result<usize, ToolError> {
    optional_u64(object, "offset")?.map_or(Ok(0), |value| {
        usize::try_from(value).map_err(|_| ToolError::new("offset is too large"))
    })
}

fn required_range(arguments: &Value) -> Result<(LocalDate, LocalDate), ToolError> {
    let object = arguments_object(arguments)?;
    reject_unknown_keys(object, &["from", "to"])?;
    let from = optional_date(object, "from")?.ok_or_else(|| ToolError::new("from is required"))?;
    let to = optional_date(object, "to")?.ok_or_else(|| ToolError::new("to is required"))?;
    validate_range(from, to)?;
    Ok((from, to))
}

fn validate_range(from: LocalDate, to: LocalDate) -> Result<(), ToolError> {
    if from > to {
        return Err(ToolError::new("from must not be after to"));
    }
    let days = to.since(from).map_or(0, |span| i64::from(span.get_days()));
    // `from` and `to` are inclusive: 365 days between endpoints is a 366-date
    // range, and 366 between endpoints is one date too many.
    if days.saturating_add(1) > MAX_RANGE_DAYS {
        return Err(ToolError::new(format!(
            "date range must be at most {MAX_RANGE_DAYS} days, inclusive"
        )));
    }
    Ok(())
}

pub(crate) fn reject_unknown_keys(
    object: &Map<String, Value>,
    allowed: &[&str],
) -> Result<(), ToolError> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(ToolError::new(format!("unknown argument: {key}")));
        }
    }
    Ok(())
}

fn parse_state(text: &str) -> Option<State> {
    match text {
        "inbox" => Some(State::Inbox),
        "active" => Some(State::Active),
        "waiting" => Some(State::Waiting),
        "done" => Some(State::Done),
        "dropped" => Some(State::Dropped),
        _ => None,
    }
}

fn parse_kind(text: &str) -> Option<Kind> {
    match text {
        "deep" => Some(Kind::Deep),
        "reactive" => Some(Kind::Reactive),
        "admin" => Some(Kind::Admin),
        _ => None,
    }
}

const fn state_name(state: State) -> &'static str {
    match state {
        State::Inbox => "inbox",
        State::Active => "active",
        State::Waiting => "waiting",
        State::Done => "done",
        State::Dropped => "dropped",
    }
}

const fn block_kind_name(kind: BlockKind) -> &'static str {
    match kind {
        BlockKind::Deep => "deep",
        BlockKind::Reactive => "reactive",
        BlockKind::Admin => "admin",
    }
}

const fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Deep => "deep",
        Kind::Reactive => "reactive",
        Kind::Admin => "admin",
    }
}

/// Schema of `repeat_block`: the block a repeating task usually lands in.
fn repeat_block_schema() -> Value {
    json!({
        "type": ["object", "null"],
        "description": "Preferred block for the series; needs a repeat rule. null clears it.",
        "properties": {
            "start": {"type": "string", "description": "Block start, HH:MM."},
            "kind": {"type": "string", "enum": ["deep", "reactive", "admin"]}
        },
        "required": ["start", "kind"],
        "additionalProperties": false
    })
}

/// The `recurrence` object of a task, or null for a one-off task.
fn recurrence_json(task: &Task) -> Value {
    let Some(rule) = task.recurrence else {
        return Value::Null;
    };
    json!({
        "rule": rule.to_canonical(),
        "label": rule.english_label(),
        "anchor": task.recur_anchor.map(|date| date.to_string()),
        "series_id": task.series_id.map(|id| id.to_string()),
        "block": task.pref_block.map(|block| json!({
            "start": format!("{:02}:{:02}", block.start_min / 60, block.start_min % 60),
            "kind": block_kind_name(block.kind),
        })),
    })
}

fn task_summary(task: &Task) -> Value {
    json!({
        "id": task.id.to_string(),
        "title": task.title,
        "state": state_name(task.state),
        "priority": task.priority.as_u8(),
        "kind": kind_name(task.kind),
        "project_id": task.project_id.map(|id| id.to_string()),
        "section_id": task.section_id.map(|id| id.to_string()),
        "due_on": task.due_on.map(|date| date.to_string()),
        "deadline_on": task.deadline_on.map(|date| date.to_string()),
        "estimate_min": task.estimate_min,
        "assignee_id": task.assignee_id.map(|id| id.to_string()),
        "chase_on": task.chase_on.map(|date| date.to_string()),
        "block_id": task.block_id.map(|id| id.to_string()),
        "snooze_until": task.snooze_until.map(|at| at.to_string()),
        "recurrence": recurrence_json(task),
        "created_at": task.created_at.to_string(),
        "updated_at": task.updated_at.to_string(),
    })
}

fn task_full(task: &Task, include_notes: bool) -> Value {
    let mut value = json!({
        "id": task.id.to_string(),
        "title": task.title,
        "state": state_name(task.state),
        "priority": task.priority.as_u8(),
        "kind": kind_name(task.kind),
        "project_id": task.project_id.map(|id| id.to_string()),
        "section_id": task.section_id.map(|id| id.to_string()),
        "block_id": task.block_id.map(|id| id.to_string()),
        "planned_order": task.planned_order,
        "due_on": task.due_on.map(|date| date.to_string()),
        "deadline_on": task.deadline_on.map(|date| date.to_string()),
        "estimate_min": task.estimate_min,
        "snooze_until": task.snooze_until.map(|at| at.to_string()),
        "started_at": task.started_at.map(|at| at.to_string()),
        "activated_at": task.activated_at.map(|at| at.to_string()),
        "completed_at": task.completed_at.map(|at| at.to_string()),
        "dropped_at": task.dropped_at.map(|at| at.to_string()),
        "assignee_id": task.assignee_id.map(|id| id.to_string()),
        "delegated_at": task.delegated_at.map(|at| at.to_string()),
        "chase_on": task.chase_on.map(|date| date.to_string()),
        "recurrence": recurrence_json(task),
        "created_at": task.created_at.to_string(),
        "updated_at": task.updated_at.to_string(),
    });
    if include_notes && let Some(object) = value.as_object_mut() {
        object.insert(String::from("notes"), json!(task.notes));
    }
    value
}

fn estimate_of(task: &Task) -> u32 {
    u32::from(
        task.estimate_min
            .unwrap_or_else(|| task.kind.default_estimate_min()),
    )
}

fn planned_totals(blocks: &[Block], from: LocalDate, to: LocalDate) -> PlannedTotals {
    let mut totals = PlannedTotals::default();
    for block in blocks {
        if block.date < from || block.date > to {
            continue;
        }
        totals.add(
            block.kind,
            block.project_id,
            u32::from(block.duration_min()),
        );
    }
    totals
}

/// Counts tasks planned before `from` that are still open as of `to`.
///
/// The plan is reconstructed from `TaskPlanned`, `PlanAccepted`, and
/// `HeldResolved.after.assignments` events because `Task::block_id` is live
/// placement only. A task is excluded when a `Completed` or `Dropped` event
/// falls on or before `to`. Delegation is an exit only until a later `Resumed`
/// event by `to`: a task waiting at `to` is excluded, while a task delegated
/// and then resumed before `to` is active again and counts. This is history as
/// of `to`; today's task rows do not change a past report.
///
/// Current rows then reconcile the two undo blind spots: a deleted row (an
/// undone capture) is excluded, while a non-terminal, non-waiting row (an
/// undone completion or drop) is included again. A terminal row is included
/// only when its terminal date is after `to`.
fn carryover_count(
    events: &[Event],
    tasks: &[Task],
    context: &ToolContext,
    from: LocalDate,
    to: LocalDate,
) -> usize {
    let mut planned: BTreeSet<TaskId> = BTreeSet::new();
    for event in events {
        if context.date_of(event.at) >= from {
            continue;
        }
        match event.kind {
            EventKind::TaskPlanned => {
                if let Some(task) = event.task_id {
                    planned.insert(task);
                }
            }
            EventKind::PlanAccepted | EventKind::HeldResolved => {
                insert_assignment_ids(event, &mut planned);
            }
            _ => {}
        }
    }

    let mut ordered: Vec<&Event> = events
        .iter()
        .filter(|event| context.date_of(event.at) <= to)
        .collect();
    ordered.sort_by_key(|event| event.at);
    let mut waiting: BTreeSet<TaskId> = BTreeSet::new();
    let mut terminal: BTreeSet<TaskId> = BTreeSet::new();
    for event in ordered {
        let Some(task) = event.task_id else {
            continue;
        };
        match event.kind {
            EventKind::Delegated => {
                waiting.insert(task);
            }
            EventKind::Resumed => {
                waiting.remove(&task);
            }
            EventKind::Completed | EventKind::Dropped => {
                terminal.insert(task);
            }
            _ => {}
        }
    }
    let mut carried: BTreeSet<TaskId> = planned
        .difference(&terminal)
        .filter(|task| !waiting.contains(task))
        .copied()
        .collect();

    // Reconcile against current rows so undo is visible: a deleted capture row
    // disappears, an undone completion/drop becomes open again, and a terminal
    // row only counts when it actually closed after `to`.
    let current: HashMap<TaskId, &Task> = tasks.iter().map(|task| (task.id, task)).collect();
    for task_id in &planned {
        let Some(task) = current.get(task_id) else {
            carried.remove(task_id);
            continue;
        };
        match task.state {
            State::Waiting => {
                carried.remove(task_id);
            }
            State::Inbox | State::Active => {
                carried.insert(*task_id);
            }
            State::Done | State::Dropped => {
                let closed = task.completed_at.or(task.dropped_at);
                let after_to = closed.is_some_and(|at| context.date_of(at) > to);
                if after_to {
                    carried.insert(*task_id);
                } else {
                    carried.remove(task_id);
                }
            }
        }
    }
    carried.len()
}

/// Adds the task ids named by an event's `after.assignments` array.
fn insert_assignment_ids(event: &Event, planned: &mut BTreeSet<TaskId>) {
    let Some(assignments) = event
        .after
        .as_ref()
        .and_then(|value| value.get("assignments"))
        .and_then(Value::as_array)
    else {
        return;
    };
    for assignment in assignments {
        let task = assignment
            .get("task_id")
            .and_then(Value::as_str)
            .and_then(|text| text.parse::<TaskId>().ok());
        if let Some(task) = task {
            planned.insert(task);
        }
    }
}

/// Returns the peak number of active tasks in flight between `from` and `to`.
///
/// Intervals come from `Started`, `Resumed`, `Delegated`, `Completed`, and
/// `Dropped` events: a start opens an interval, a delegation or terminal event
/// closes it, and a resume opens a new one only when its snapshot says the task
/// had started. The waiting gap between delegation and resume is therefore
/// never counted. A task that is currently active with `started_at` set was
/// restored by undo, so its historical terminal events are ignored and the last
/// stint stays open through the range end. Open intervals are clipped to the
/// range, and end-before-start ties keep touching intervals separate.
fn wip_peak(
    events: &[Event],
    tasks: &[Task],
    context: &ToolContext,
    from: LocalDate,
    to: LocalDate,
) -> usize {
    let range_start = context.start_of_day(from);
    let range_end = context.start_of_day(to.saturating_add(1.days()));
    let restored: HashSet<TaskId> = tasks
        .iter()
        .filter(|task| task.state == State::Active && task.started_at.is_some())
        .map(|task| task.id)
        .collect();

    let mut ordered: Vec<&Event> = events
        .iter()
        .filter(|event| {
            matches!(
                event.kind,
                EventKind::Started
                    | EventKind::Resumed
                    | EventKind::Delegated
                    | EventKind::Completed
                    | EventKind::Dropped
            )
        })
        .collect();
    ordered.sort_by_key(|event| event.at);

    let mut open: HashMap<TaskId, Timestamp> = HashMap::new();
    let mut spans: Vec<(Timestamp, Timestamp)> = Vec::new();
    for event in ordered {
        let Some(task) = event.task_id else {
            continue;
        };
        match event.kind {
            EventKind::Started => {
                open.entry(task).or_insert(event.at);
            }
            EventKind::Resumed => {
                if resumed_was_started(event) {
                    open.entry(task).or_insert(event.at);
                }
            }
            EventKind::Delegated | EventKind::Completed | EventKind::Dropped => {
                if event.kind != EventKind::Delegated && restored.contains(&task) {
                    continue;
                }
                if let Some(started) = open.remove(&task)
                    && event.at > started
                {
                    spans.push((started, event.at));
                }
            }
            _ => {}
        }
    }
    for (_, started) in open {
        spans.push((started, range_end));
    }

    let mut edges: Vec<(Timestamp, i32)> = Vec::new();
    for (started, ended) in spans {
        let start = started.max(range_start);
        let end = ended.min(range_end);
        if end <= start {
            continue;
        }
        edges.push((start, 1));
        edges.push((end, -1));
    }
    edges.sort_by_key(|(at, delta)| (*at, *delta));
    let mut active = 0_i32;
    let mut peak = 0_i32;
    for (_, delta) in edges {
        active += delta;
        peak = peak.max(active);
    }
    usize::try_from(peak).unwrap_or(0)
}

/// Returns whether a `Resumed` event's after-snapshot records a start.
fn resumed_was_started(event: &Event) -> bool {
    event
        .after
        .as_ref()
        .and_then(|value| value.get("started_at"))
        .is_some_and(|started| !started.is_null())
}

fn held_action(event: &Event) -> Option<&str> {
    event
        .after
        .as_ref()
        .and_then(|value| value.get("action"))
        .and_then(Value::as_str)
        .or_else(|| {
            event
                .before
                .as_ref()
                .and_then(|value| value.get("action"))
                .and_then(Value::as_str)
        })
}

fn ratio(part: u32, total: u32) -> Option<f64> {
    if total == 0 {
        return None;
    }
    Some(f64::from(part) / f64::from(total))
}

fn optional_ratio(part: u32, total: u32) -> Value {
    ratio(part, total).map_or(Value::Null, |value| json!(round4(value)))
}

fn median(values: &[f64]) -> Option<f64> {
    match values.len() {
        0 => None,
        count if count % 2 == 0 => {
            let left = values.get(count / 2 - 1).copied()?;
            let right = values.get(count / 2).copied()?;
            Some(f64::midpoint(left, right))
        }
        count => values.get(count / 2).copied(),
    }
}

fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn round4(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0
}

fn order_key(value: &Value) -> &str {
    value
        .get("project_id")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

/// Returns the audit-log path inside `home`.
#[must_use]
pub fn audit_path_in(home: &Path) -> PathBuf {
    tally_platform::support_directory(home).join("mcp-audit.log")
}

/// Creates the audit directory as owner-only (`0700`) on Unix.
fn ensure_private_directory(path: &Path) -> Result<(), ToolError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};

        let mut builder = fs::DirBuilder::new();
        builder.recursive(true).mode(0o700);
        builder.create(path).map_err(|error| {
            ToolError::new(format!("could not create the audit folder: {error}"))
        })?;
        if let Err(error) = fs::set_permissions(path, fs::Permissions::from_mode(0o700)) {
            eprintln!(
                "tally-mcp: warning: could not secure the audit folder at {}: {error}",
                path.display()
            );
        }
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(path).map_err(|error| {
            ToolError::new(format!("could not create the audit folder: {error}"))
        })?;
    }
    Ok(())
}

/// Opens the append-only audit log as owner-only (`0600`) on Unix.
fn open_private_audit(path: &Path) -> Result<std::fs::File, ToolError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};

        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)
            .map_err(|error| {
                ToolError::new(format!(
                    "could not open the audit log at {}: {error}",
                    path.display()
                ))
            })?;
        if let Err(error) = fs::set_permissions(path, fs::Permissions::from_mode(0o600)) {
            eprintln!(
                "tally-mcp: warning: could not secure the audit log at {}: {error}",
                path.display()
            );
        }
        Ok(file)
    }
    #[cfg(not(unix))]
    {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|error| {
                ToolError::new(format!(
                    "could not open the audit log at {}: {error}",
                    path.display()
                ))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::strategy::Strategy as _;
    use tally_core::{
        BlockId, Flexibility, Person, PreferredBlock, Project, Recurrence, Section, SectionId,
    };

    #[test]
    fn writes_use_domain_commands_and_refuse_a_locked_vault() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tally.db");
        let key = [7u8; 32];
        drop(TaskStore::open(&path, &key).unwrap());
        let reader = TaskStore::open_readonly(&path, &key).unwrap();
        let provider = tally_store::StaticKeyProvider::some(key);
        let service =
            ToolService::new(&reader, dir.path().join("audit.log")).with_writer(&path, &provider);
        let lock = VaultLock::acquire(&path).unwrap();
        assert!(
            service
                .invoke("create_task", &json!({"text":"first"}), &context())
                .is_err()
        );
        drop(lock);
        let result = service
            .invoke("create_task", &json!({"text":"first"}), &context())
            .unwrap();
        let id = result.payload["id"].as_str().unwrap();
        service
            .invoke(
                "update_task",
                &json!({"id":id,"title":"changed","notes":"notes","due_on":"2026-12-10"}),
                &context(),
            )
            .unwrap();
        let task = reader.get(&id.parse().unwrap()).unwrap().unwrap();
        assert_eq!(task.title, "changed");
        assert_eq!(task.notes.as_deref(), Some("notes"));
        assert_eq!(task.due_on, Some(d(2026, 12, 10)));
        service
            .invoke("complete_task", &json!({"id":id}), &context())
            .unwrap();
        assert_eq!(
            reader.get(&id.parse().unwrap()).unwrap().unwrap().state,
            State::Done
        );
    }

    /// A writable service over a fresh vault, with its read-only handle.
    fn repeat_service(
        dir: &tempfile::TempDir,
    ) -> (
        TaskStore,
        std::path::PathBuf,
        tally_store::StaticKeyProvider,
    ) {
        let path = dir.path().join("tally.db");
        let key = [7u8; 32];
        drop(TaskStore::open(&path, &key).unwrap());
        let reader = TaskStore::open_readonly(&path, &key).unwrap();
        (reader, path, tally_store::StaticKeyProvider::some(key))
    }

    #[test]
    fn create_task_with_repeat_sets_rule() {
        let dir = tempfile::tempdir().unwrap();
        let (reader, path, provider) = repeat_service(&dir);
        let service =
            ToolService::new(&reader, dir.path().join("audit.log")).with_writer(&path, &provider);
        let created = service
            .invoke(
                "create_task",
                &json!({"text":"water plants","repeat":"every 2 weeks on fri","repeat_block":{"start":"09:30","kind":"deep"}}),
                &context(),
            )
            .unwrap();
        let id = created.payload["id"].as_str().unwrap().to_owned();
        let task = reader.get(&id.parse().unwrap()).unwrap().unwrap();
        assert_eq!(
            task.recurrence.map(Recurrence::to_canonical).as_deref(),
            Some("w:2:fri")
        );
        assert_eq!(
            task.pref_block,
            Some(PreferredBlock {
                start_min: 570,
                kind: BlockKind::Deep
            })
        );
        let shown = service
            .invoke("get_task", &json!({"id": id}), &context())
            .unwrap()
            .payload;
        assert_eq!(shown["task"]["recurrence"]["rule"], "w:2:fri");
        assert_eq!(shown["task"]["recurrence"]["label"], "every 2 weeks on Fri");
        assert_eq!(
            shown["task"]["recurrence"]["block"],
            json!({"start":"09:30","kind":"deep"})
        );

        let bad = service.invoke(
            "create_task",
            &json!({"text":"x","repeat":"whenever"}),
            &context(),
        );
        assert_eq!(bad.unwrap_err().to_string(), "repeat: not a repeat rule");
    }

    #[test]
    fn create_task_with_a_bare_repeat_anchors_on_the_captured_due_date() {
        let dir = tempfile::tempdir().unwrap();
        let (reader, path, provider) = repeat_service(&dir);
        let service =
            ToolService::new(&reader, dir.path().join("audit.log")).with_writer(&path, &provider);
        // A week out never shares today's day of month or misses its weekday.
        let due = ToolContext::system().today.checked_add(7.days()).unwrap();
        let created = service
            .invoke(
                "create_task",
                &json!({"text": format!("Pay rent ~{due}"), "repeat": "monthly"}),
                &context(),
            )
            .unwrap();
        let task = reader
            .get(&created.payload["id"].as_str().unwrap().parse().unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(task.due_on, Some(due));
        assert_eq!(
            task.recurrence,
            Some(Recurrence::Monthly {
                day: u8::try_from(due.day()).unwrap()
            })
        );
    }

    #[test]
    fn update_task_null_repeat_and_due_clears_both() {
        let dir = tempfile::tempdir().unwrap();
        let (reader, path, provider) = repeat_service(&dir);
        let service =
            ToolService::new(&reader, dir.path().join("audit.log")).with_writer(&path, &provider);
        let created = service
            .invoke(
                "create_task",
                &json!({"text":"stretch","repeat":"every day"}),
                &context(),
            )
            .unwrap();
        let id = created.payload["id"].as_str().unwrap().to_owned();
        assert!(
            service
                .invoke("update_task", &json!({"id":id,"due_on":null}), &context())
                .is_err(),
            "a recurring task keeps its due date"
        );
        service
            .invoke(
                "update_task",
                &json!({"id":id,"repeat":null,"due_on":null}),
                &context(),
            )
            .unwrap();
        let task = reader.get(&id.parse().unwrap()).unwrap().unwrap();
        assert_eq!(task.recurrence, None);
        assert_eq!(task.due_on, None);
    }

    #[test]
    fn update_task_changes_only_the_repeat_block() {
        let dir = tempfile::tempdir().unwrap();
        let (reader, path, provider) = repeat_service(&dir);
        let service =
            ToolService::new(&reader, dir.path().join("audit.log")).with_writer(&path, &provider);
        let created = service
            .invoke(
                "create_task",
                &json!({"text":"stretch","repeat":"every day","repeat_block":{"start":"09:30","kind":"deep"}}),
                &context(),
            )
            .unwrap();
        let id = created.payload["id"].as_str().unwrap().to_owned();
        service
            .invoke(
                "update_task",
                &json!({"id":id,"repeat_block":{"start":"13:37","kind":"reactive"}}),
                &context(),
            )
            .unwrap();
        let task = reader.get(&id.parse().unwrap()).unwrap().unwrap();
        assert_eq!(
            task.recurrence.map(Recurrence::to_canonical).as_deref(),
            Some("d:1")
        );
        assert_eq!(
            task.pref_block,
            Some(PreferredBlock {
                start_min: 817,
                kind: BlockKind::Reactive
            })
        );
        service
            .invoke(
                "update_task",
                &json!({"id":id,"repeat_block":{"start":"14:00","kind":"admin"}}),
                &context(),
            )
            .unwrap();
        let task = reader.get(&id.parse().unwrap()).unwrap().unwrap();
        assert_eq!(
            task.pref_block,
            Some(PreferredBlock {
                start_min: 840,
                kind: BlockKind::Admin
            })
        );
    }

    #[test]
    fn update_task_null_repeat_block_on_a_plain_task_is_a_plain_edit() {
        let dir = tempfile::tempdir().unwrap();
        let (reader, path, provider) = repeat_service(&dir);
        let service =
            ToolService::new(&reader, dir.path().join("audit.log")).with_writer(&path, &provider);
        let created = service
            .invoke("create_task", &json!({"text":"once"}), &context())
            .unwrap();
        let id = created.payload["id"].as_str().unwrap().to_owned();
        service
            .invoke(
                "update_task",
                &json!({"id":id,"title":"once more","repeat_block":null}),
                &context(),
            )
            .unwrap();
        let task = reader.get(&id.parse().unwrap()).unwrap().unwrap();
        assert_eq!(task.title, "once more");
        assert_eq!(task.recurrence, None);
        assert_eq!(task.pref_block, None);
        let refused = service.invoke(
            "update_task",
            &json!({"id":id,"repeat_block":{"start":"09:00","kind":"deep"}}),
            &context(),
        );
        assert_eq!(
            refused.unwrap_err().to_string(),
            "repeat_block needs a repeat rule"
        );
    }

    #[test]
    fn complete_task_returns_next_id() {
        let dir = tempfile::tempdir().unwrap();
        let (reader, path, provider) = repeat_service(&dir);
        let service =
            ToolService::new(&reader, dir.path().join("audit.log")).with_writer(&path, &provider);
        let created = service
            .invoke(
                "create_task",
                &json!({"text":"stretch","repeat":"every day"}),
                &context(),
            )
            .unwrap();
        let id = created.payload["id"].as_str().unwrap().to_owned();
        let done = service
            .invoke("complete_task", &json!({"id":id}), &context())
            .unwrap()
            .payload;
        assert_eq!(done["id"], id);
        let next = done["next_id"].as_str().unwrap();
        assert_ne!(next, id);
        let next_task = reader.get(&next.parse().unwrap()).unwrap().unwrap();
        assert_eq!(done["next_due_on"], next_task.due_on.unwrap().to_string());

        let plain = service
            .invoke("create_task", &json!({"text":"once"}), &context())
            .unwrap();
        let plain_id = plain.payload["id"].as_str().unwrap();
        let done = service
            .invoke("complete_task", &json!({"id":plain_id}), &context())
            .unwrap()
            .payload;
        assert_eq!(done["id"], plain_id);
        assert!(done.get("next_id").is_none());
    }

    #[test]
    fn get_task_includes_recurrence() {
        let plain = Task::new("once", at(d(2026, 12, 3), 12, 0)).unwrap();
        assert_eq!(task_summary(&plain)["recurrence"], Value::Null);
        assert_eq!(task_full(&plain, false)["recurrence"], Value::Null);
        let mut task = plain;
        task.recurrence = Some(Recurrence::Monthly { day: 1 });
        task.recur_anchor = Some(d(2026, 12, 1));
        task.series_id = Some(task.id);
        let shown = task_summary(&task)["recurrence"].clone();
        assert_eq!(shown["rule"], "m:1");
        assert_eq!(shown["label"], "monthly on the 1st");
        assert_eq!(shown["anchor"], "2026-12-01");
        assert_eq!(shown["series_id"], task.id.to_string());
        assert_eq!(shown["block"], Value::Null);
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(24))]

        /// Any valid rule text goes through create_task and comes back from
        /// get_task as the rule's canonical form.
        #[test]
        fn any_valid_rule_text_round_trips_to_canonical(
            case in proptest::prop_oneof![
                (1u16..=60).prop_map(|n| (format!("every {n} days"), format!("d:{n}"))),
                (1u8..=31).prop_map(|d| (format!("monthly on the {d}"), format!("m:{d}"))),
                (1u8..=4, proptest::sample::subsequence(
                    vec!["mon", "tue", "wed", "thu", "fri", "sat", "sun"], 1..=7))
                    .prop_map(|(n, days)| (
                        format!("every {n} weeks on {}", days.join(" ")),
                        format!("w:{n}:{}", days.join(",")),
                    )),
            ]
        ) {
            let (text, canonical) = case;
            let dir = tempfile::tempdir().unwrap();
            let (reader, path, provider) = repeat_service(&dir);
            let service = ToolService::new(&reader, dir.path().join("audit.log"))
                .with_writer(&path, &provider);
            let created = service
                .invoke("create_task", &json!({"text":"t","repeat":text}), &context())
                .unwrap();
            let id = created.payload["id"].as_str().unwrap();
            let shown = service
                .invoke("get_task", &json!({"id": id}), &context())
                .unwrap()
                .payload;
            proptest::prop_assert_eq!(shown["task"]["recurrence"]["rule"].as_str(), Some(canonical.as_str()));
        }
    }

    #[test]
    fn planning_tools_read_the_day_and_plan_through_a_template_slot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tally.db");
        let key = [7u8; 32];
        drop(TaskStore::open(&path, &key).unwrap());
        let reader = TaskStore::open_readonly(&path, &key).unwrap();
        let provider = tally_store::StaticKeyProvider::some(key);
        let service =
            ToolService::new(&reader, dir.path().join("audit.log")).with_writer(&path, &provider);
        let now = ToolContext::system();
        // A Monday at least a week out, so the clock never makes it "past".
        let mut monday = now.today.checked_add(7.days()).unwrap();
        while monday.weekday() != jiff::civil::Weekday::Monday {
            monday = monday.checked_add(1.days()).unwrap();
        }
        let created = service
            .invoke("create_task", &json!({"text":"write the brief"}), &now)
            .unwrap();
        let id = created.payload["id"].as_str().unwrap().to_owned();
        service
            .invoke("accept_task", &json!({"id": id}), &now)
            .unwrap();

        let plan = service
            .invoke("day_plan", &json!({"date": monday.to_string()}), &now)
            .unwrap()
            .payload;
        assert_eq!(plan["blocks"], json!([]));
        let slots = plan["template_slots"].as_array().unwrap();
        assert!(
            slots.iter().any(|slot| slot["start"] == "15:00"),
            "{slots:?}"
        );
        assert!(
            plan["not_planned"]
                .as_array()
                .unwrap()
                .iter()
                .any(|task| task["id"] == id.as_str())
        );

        let planned = service
            .invoke(
                "plan_task",
                &json!({"id": id, "date": monday.to_string(), "start": "15:00"}),
                &now,
            )
            .unwrap()
            .payload;
        let block = planned["block_id"].as_str().unwrap().to_owned();
        let plan = service
            .invoke("day_plan", &json!({"date": monday.to_string()}), &now)
            .unwrap()
            .payload;
        let row = plan["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["block_id"] == block.as_str())
            .unwrap()
            .clone();
        assert_eq!(row["start"], "15:00");
        assert_eq!(row["tasks"][0]["id"], id.as_str());
        assert_eq!(
            plan["template_slots"],
            json!([]),
            "the day has its blocks now"
        );

        let error = service
            .invoke(
                "plan_task",
                &json!({"id": id, "date": monday.to_string(), "start": "06:00"}),
                &now,
            )
            .unwrap_err();
        assert!(
            error.message().contains("no block starts at 06:00"),
            "{}",
            error.message()
        );
        service
            .invoke("unplan_task", &json!({"id": id}), &now)
            .unwrap();
        assert_eq!(
            reader.get(&id.parse().unwrap()).unwrap().unwrap().block_id,
            None
        );
    }

    #[test]
    fn a_running_app_takes_the_write_over_the_bridge() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tally.db");
        let key = [7u8; 32];
        drop(TaskStore::open(&path, &key).unwrap());
        let reader = TaskStore::open_readonly(&path, &key).unwrap();
        let provider = tally_store::StaticKeyProvider::some(key);
        let service =
            ToolService::new(&reader, dir.path().join("audit.log")).with_writer(&path, &provider);
        let socket = crate::app_bridge::socket_path(&path);
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        // The "app" holds the lock, as Tally does while it runs.
        let lock = VaultLock::acquire(&path).unwrap();
        let app = std::thread::spawn(move || {
            for _ in 0..2 {
                let (stream, _) = listener.accept().unwrap();
                crate::app_bridge::serve_connection(stream, |tool, arguments| {
                    Ok(json!({"id": arguments["id"], "tool": tool}))
                })
                .unwrap();
            }
        });
        let result = service
            .invoke(
                "complete_task",
                &json!({"id": "01ARZ3NDEKTSV4RRFFQ69G5FAV"}),
                &context(),
            )
            .unwrap();
        assert_eq!(result.payload["tool"], "complete_task", "the app ran it");
        assert!(result.payload["generated_at"].is_string());
        let refused = crate::app_bridge::forward(&socket, "list_tasks", &json!({})).unwrap();
        assert_eq!(refused.unwrap_err().message(), "not a write tool");
        app.join().unwrap();
        drop(lock);
        std::fs::remove_file(&socket).unwrap();
        assert!(
            crate::app_bridge::forward(&socket, "complete_task", &json!({})).is_none(),
            "no app listening: the caller writes itself"
        );
    }

    fn d(year: i16, month: i8, day: i8) -> LocalDate {
        jiff::civil::date(year, month, day)
    }

    fn at(day: LocalDate, hour: i8, minute: i8) -> Timestamp {
        day.at(hour, minute, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .unwrap()
            .timestamp()
    }

    fn context() -> ToolContext {
        ToolContext {
            now: at(d(2026, 12, 3), 12, 0),
            today: d(2026, 12, 3),
            zone: jiff::tz::TimeZone::UTC,
        }
    }

    struct Fixture {
        work: ProjectId,
        priya: PersonId,
        secret: TaskId,
        task_count: usize,
    }

    fn active(title: &str, created: Timestamp) -> Task {
        let mut task = Task::new(title, created).unwrap();
        task.state = State::Active;
        task.activated_at = Some(created);
        task
    }

    fn waiting(
        title: &str,
        person: PersonId,
        chase: LocalDate,
        delegated: Timestamp,
        created: Timestamp,
    ) -> Task {
        let mut task = active(title, created);
        task.delegate(person, chase, chase, delegated).unwrap();
        task
    }

    fn fixture() -> (tempfile::TempDir, TaskStore, Fixture) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = TaskStore::open(&dir.path().join("tally.db"), &[9_u8; 32]).unwrap();
        let now = at(d(2026, 11, 1), 9, 0);
        let work = Project::new("Work", now).unwrap();
        let home = Project::new("Home", now).unwrap();
        let mut archived = Project::new("Old", now).unwrap();
        archived.archive(now);
        store.insert_project(&work).unwrap();
        store.insert_project(&home).unwrap();
        store.insert_project(&archived).unwrap();
        let section = Section::new(work.id, "Now", 0).unwrap();
        store.insert_section(&section).unwrap();
        let priya = Person::new("Priya", Some(String::from("@priya")), now).unwrap();
        let sam = Person::new("Sam", None, now).unwrap();
        store.insert_person(&priya).unwrap();
        store.insert_person(&sam).unwrap();

        let mut deep = Block::new(
            d(2026, 12, 1),
            540,
            660,
            BlockKind::Deep,
            Flexibility::Committed,
            now,
        )
        .unwrap();
        deep.project_id = Some(work.id);
        store.insert_block(&deep).unwrap();
        let reactive = Block::new(
            d(2026, 12, 1),
            780,
            840,
            BlockKind::Reactive,
            Flexibility::Flexible,
            now,
        )
        .unwrap();
        store.insert_block(&reactive).unwrap();
        let mut old = Block::new(
            d(2026, 11, 20),
            540,
            600,
            BlockKind::Deep,
            Flexibility::Committed,
            now,
        )
        .unwrap();
        old.project_id = Some(work.id);
        store.insert_block(&old).unwrap();

        let secret = seed_open_tasks(&mut store, work.id, home.id, section.id, deep.id, old.id);
        seed_waiting_tasks(&mut store, work.id, home.id, priya.id, sam.id);
        let (done, follow_up) = seed_terminal_tasks(&mut store, work.id, home.id);
        seed_events(&store, done, follow_up);

        let fixture = Fixture {
            work: work.id,
            priya: priya.id,
            secret,
            task_count: 12,
        };
        (dir, store, fixture)
    }

    fn seed_open_tasks(
        store: &mut TaskStore,
        work: ProjectId,
        home: ProjectId,
        section: SectionId,
        block: BlockId,
        old_block: BlockId,
    ) -> TaskId {
        let created = at(d(2026, 11, 30), 8, 0);
        let mut first = active("Write migration plan", created);
        first.project_id = Some(work);
        first.section_id = Some(section);
        first.kind = Kind::Deep;
        first.priority = Priority::P1;
        first.estimate_min = Some(90);
        first.due_on = Some(d(2026, 12, 1));
        first.notes = Some(String::from("SECRET NOTE ALPHA"));
        first.plan(Some(block), Some(0), created);
        store.insert(&first).unwrap();

        let mut second = active("Reply to customer", at(d(2026, 11, 30), 9, 0));
        second.project_id = Some(home);
        second.kind = Kind::Reactive;
        second.priority = Priority::P2;
        second.estimate_min = Some(30);
        second.deadline_on = Some(d(2026, 12, 2));
        second.plan(Some(block), Some(1), at(d(2026, 11, 30), 9, 0));
        store.insert(&second).unwrap();

        let mut inbox = Task::new("Inbox admin", at(d(2026, 12, 2), 9, 0)).unwrap();
        inbox.project_id = Some(work);
        inbox.kind = Kind::Admin;
        inbox.estimate_min = Some(20);
        inbox.due_on = Some(d(2026, 12, 10));
        store.insert(&inbox).unwrap();

        let mut carryover = active("Carryover deep work", at(d(2026, 11, 15), 9, 0));
        carryover.project_id = Some(work);
        carryover.kind = Kind::Admin;
        carryover.estimate_min = Some(45);
        carryover.plan(Some(old_block), Some(0), at(d(2026, 11, 15), 9, 0));
        store.insert(&carryover).unwrap();

        let mut overdue = active("Overdue invoice", at(d(2026, 11, 10), 9, 0));
        overdue.project_id = Some(work);
        overdue.kind = Kind::Admin;
        overdue.estimate_min = Some(20);
        overdue.due_on = Some(d(2026, 11, 20));
        store.insert(&overdue).unwrap();

        let mut extra = Task::new("Extra admin", at(d(2026, 12, 4), 9, 0)).unwrap();
        extra.project_id = Some(home);
        extra.kind = Kind::Admin;
        extra.estimate_min = Some(10);
        store.insert(&extra).unwrap();

        first.id
    }

    fn seed_waiting_tasks(
        store: &mut TaskStore,
        work: ProjectId,
        home: ProjectId,
        priya: PersonId,
        sam: PersonId,
    ) {
        let mut first = waiting(
            "Waiting on Priya report",
            priya,
            d(2026, 12, 2),
            at(d(2026, 12, 1), 10, 0),
            at(d(2026, 12, 1), 9, 0),
        );
        first.project_id = Some(work);
        first.estimate_min = Some(15);
        store.insert(&first).unwrap();

        let mut second = waiting(
            "Ask Priya about budget",
            priya,
            d(2026, 12, 5),
            at(d(2026, 12, 3), 9, 0),
            at(d(2026, 12, 3), 8, 0),
        );
        second.project_id = Some(home);
        second.estimate_min = Some(15);
        store.insert(&second).unwrap();

        let mut third = waiting(
            "Sam's design review",
            sam,
            d(2026, 12, 3),
            at(d(2026, 11, 28), 9, 0),
            at(d(2026, 11, 27), 9, 0),
        );
        third.project_id = Some(work);
        third.kind = Kind::Deep;
        third.estimate_min = Some(30);
        store.insert(&third).unwrap();
    }

    fn seed_terminal_tasks(
        store: &mut TaskStore,
        work: ProjectId,
        home: ProjectId,
    ) -> (TaskId, TaskId) {
        let mut shipped = active("Ship release", at(d(2026, 12, 1), 8, 0));
        shipped.project_id = Some(work);
        shipped.kind = Kind::Deep;
        shipped.estimate_min = Some(60);
        shipped.started_at = Some(at(d(2026, 12, 2), 8, 30));
        shipped.complete(at(d(2026, 12, 2), 10, 0)).unwrap();
        store.insert(&shipped).unwrap();

        let mut dropped = Task::new("Drop old idea", at(d(2026, 12, 2), 8, 0)).unwrap();
        dropped.project_id = Some(work);
        dropped.notes = Some(String::from("SECRET NOTE BETA"));
        dropped.drop_task(at(d(2026, 12, 2), 11, 0)).unwrap();
        store.insert(&dropped).unwrap();

        let mut follow_up = active("Completed follow-up", at(d(2026, 11, 29), 9, 0));
        follow_up.project_id = Some(home);
        follow_up.kind = Kind::Deep;
        follow_up.estimate_min = Some(30);
        follow_up.started_at = Some(at(d(2026, 12, 2), 8, 0));
        follow_up.complete(at(d(2026, 12, 2), 9, 30)).unwrap();
        store.insert(&follow_up).unwrap();

        (shipped.id, follow_up.id)
    }

    fn event(kind: EventKind, at: Timestamp, task: Option<TaskId>, action: Option<&str>) -> Event {
        Event {
            id: TaskId::new().into(),
            task_id: task,
            kind,
            at,
            reason: None,
            before: None,
            after: action.map(|action| json!({ "action": action })),
        }
    }

    fn seed_events(store: &TaskStore, shipped: TaskId, follow_up: TaskId) {
        seed_plan_events(store);
        let tasks = store.all().unwrap();
        let find = |title: &str| tasks.iter().find(|task| task.title == title).unwrap().id;
        let inbox = find("Inbox admin");
        let dropped = find("Drop old idea");
        let priya = find("Waiting on Priya report");
        let sam = find("Sam's design review");
        let ask = find("Ask Priya about budget");
        let first = find("Write migration plan");

        let events = [
            event(
                EventKind::Started,
                at(d(2026, 12, 2), 8, 30),
                Some(shipped),
                None,
            ),
            event(
                EventKind::Started,
                at(d(2026, 12, 2), 8, 0),
                Some(follow_up),
                None,
            ),
            event(
                EventKind::Completed,
                at(d(2026, 12, 2), 10, 0),
                Some(shipped),
                None,
            ),
            event(
                EventKind::Completed,
                at(d(2026, 12, 2), 9, 30),
                Some(follow_up),
                None,
            ),
            event(
                EventKind::Dropped,
                at(d(2026, 12, 2), 11, 0),
                Some(dropped),
                None,
            ),
            event(
                EventKind::Snoozed,
                at(d(2026, 12, 2), 12, 0),
                Some(inbox),
                None,
            ),
            event(
                EventKind::Delegated,
                at(d(2026, 12, 1), 10, 0),
                Some(priya),
                None,
            ),
            event(
                EventKind::Delegated,
                at(d(2026, 11, 28), 9, 0),
                Some(sam),
                None,
            ),
            event(
                EventKind::Delegated,
                at(d(2026, 11, 30), 9, 0),
                Some(follow_up),
                None,
            ),
            event(
                EventKind::HeldArrived,
                at(d(2026, 12, 1), 10, 0),
                Some(inbox),
                None,
            ),
            event(
                EventKind::HeldResolved,
                at(d(2026, 12, 1), 10, 5),
                Some(inbox),
                Some("defer"),
            ),
            event(
                EventKind::HeldResolved,
                at(d(2026, 12, 2), 14, 0),
                Some(first),
                Some("swap"),
            ),
            event(
                EventKind::HeldResolved,
                at(d(2026, 12, 3), 9, 0),
                Some(ask),
                Some("dismiss"),
            ),
        ];
        for event in &events {
            store.append(event).unwrap();
        }
    }

    fn seed_plan_events(store: &TaskStore) {
        let tasks = store.all().unwrap();
        let carryover = tasks
            .iter()
            .find(|task| task.title == "Carryover deep work")
            .unwrap()
            .id;
        let old_block = store
            .all_blocks()
            .unwrap()
            .into_iter()
            .find(|block| block.date == d(2026, 11, 20))
            .unwrap()
            .id;
        let mut planned_before = event(
            EventKind::TaskPlanned,
            at(d(2026, 11, 15), 9, 0),
            Some(carryover),
            None,
        );
        planned_before.after = Some(json!({ "block_id": old_block.to_string() }));
        let moved_block = store
            .all_blocks()
            .unwrap()
            .into_iter()
            .find(|block| block.date == d(2026, 12, 1))
            .unwrap()
            .id;
        let mut moved = event(EventKind::BlockMoved, at(d(2026, 12, 1), 15, 0), None, None);
        moved.after = Some(json!({ "id": moved_block.to_string() }));
        let events = [
            planned_before,
            event(
                EventKind::PlanAccepted,
                at(d(2026, 12, 1), 9, 0),
                None,
                None,
            ),
            event(
                EventKind::PlanAccepted,
                at(d(2026, 12, 2), 9, 0),
                None,
                None,
            ),
            moved,
        ];
        for event in &events {
            store.append(event).unwrap();
        }
    }

    fn task_planned(task: TaskId, at: Timestamp, block: Option<BlockId>) -> Event {
        let mut event = event(EventKind::TaskPlanned, at, Some(task), None);
        event.after = Some(json!({ "block_id": block.map(|id| id.to_string()) }));
        event
    }

    fn invoke(store: &TaskStore, name: &str, arguments: impl Into<Value>) -> Value {
        let arguments = arguments.into();
        let service = ToolService::new(store, "unused-mcp-audit.log");
        service
            .invoke(name, &arguments, &context())
            .unwrap()
            .payload
    }

    /// Replaces random ULIDs with a stable placeholder and sorts keys so
    /// snapshots do not depend on whether `serde_json/preserve_order` is on.
    fn redact_ids(value: &mut Value) {
        match value {
            Value::Object(object) => {
                let mut entries: Vec<(String, Value)> =
                    std::mem::take(object).into_iter().collect();
                for (key, child) in &mut entries {
                    if matches!(
                        key.as_str(),
                        "id" | "project_id"
                            | "person_id"
                            | "section_id"
                            | "block_id"
                            | "assignee_id"
                    ) && child.is_string()
                    {
                        *child = json!("[id]");
                    } else {
                        redact_ids(child);
                    }
                }
                entries.sort_by(|left, right| left.0.cmp(&right.0));
                for (key, child) in entries {
                    object.insert(key, child);
                }
            }
            Value::Array(items) => {
                for item in items {
                    redact_ids(item);
                }
            }
            _ => {}
        }
    }

    fn lifecycle_store() -> (
        tempfile::TempDir,
        TaskStore,
        ProjectId,
        BlockId,
        BlockId,
        BlockId,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let store = TaskStore::open(&dir.path().join("tally.db"), &[4_u8; 32]).unwrap();
        let now = at(d(2026, 11, 1), 8, 0);
        let project = Project::new("Work", now).unwrap();
        store.insert_project(&project).unwrap();
        let mut deep = Block::new(
            d(2026, 11, 1),
            540,
            600,
            BlockKind::Deep,
            Flexibility::Committed,
            now,
        )
        .unwrap();
        deep.project_id = Some(project.id);
        store.insert_block(&deep).unwrap();
        let mut reactive = Block::new(
            d(2026, 11, 1),
            780,
            810,
            BlockKind::Reactive,
            Flexibility::Flexible,
            now,
        )
        .unwrap();
        reactive.project_id = Some(project.id);
        store.insert_block(&reactive).unwrap();
        let tomorrow = Block::new(
            d(2026, 11, 2),
            540,
            585,
            BlockKind::Deep,
            Flexibility::Committed,
            now,
        )
        .unwrap();
        store.insert_block(&tomorrow).unwrap();
        (dir, store, project.id, deep.id, reactive.id, tomorrow.id)
    }

    #[test]
    fn historical_minutes_survive_completion_and_rollover() {
        let (_dir, mut store, project, deep, _reactive, tomorrow) = lifecycle_store();

        let mut finished = active("Finish me", at(d(2026, 11, 1), 8, 0));
        finished.project_id = Some(project);
        finished.plan(Some(deep), Some(0), at(d(2026, 11, 1), 8, 0));
        store.insert(&finished).unwrap();
        let mut rolled = active("Roll me over", at(d(2026, 11, 1), 8, 5));
        rolled.project_id = Some(project);
        rolled.plan(Some(deep), Some(1), at(d(2026, 11, 1), 8, 5));
        store.insert(&rolled).unwrap();
        rolled.plan(Some(tomorrow), Some(0), at(d(2026, 11, 2), 8, 0));
        store.update(&rolled).unwrap();
        finished.complete(at(d(2026, 11, 2), 10, 0)).unwrap();
        store.update(&finished).unwrap();

        for (task, day, block) in [
            (finished.id, d(2026, 11, 1), deep),
            (rolled.id, d(2026, 11, 1), deep),
            (rolled.id, d(2026, 11, 2), tomorrow),
        ] {
            store
                .append(&task_planned(task, at(day, 8, 0), Some(block)))
                .unwrap();
        }
        store
            .append(&event(
                EventKind::Completed,
                at(d(2026, 11, 2), 10, 0),
                Some(finished.id),
                None,
            ))
            .unwrap();

        let past = invoke(
            &store,
            "day_report",
            json!({ "from": "2026-11-01", "to": "2026-11-01" }),
        );
        assert_eq!(past["planned_minutes"]["total"], 90);
        assert_eq!(past["planned_minutes"]["by_kind"]["deep"], 60);
        assert_eq!(past["planned_minutes"]["by_kind"]["reactive"], 30);

        let shares = invoke(
            &store,
            "diagnostics",
            json!({ "from": "2026-11-01", "to": "2026-11-01" }),
        );
        assert_eq!(shares["planned"]["deep_share"], 0.6667);
        assert_eq!(shares["planned"]["reactive_share"], 0.3333);

        let rollover_day = invoke(
            &store,
            "day_report",
            json!({ "from": "2026-11-02", "to": "2026-11-02" }),
        );
        assert_eq!(rollover_day["planned_minutes"]["total"], 45);
        assert_eq!(
            rollover_day["carryover"], 1,
            "the rolled-over task was planned before the day and is still open"
        );
    }

    #[test]
    fn carryover_is_reconstructed_from_plan_events() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = TaskStore::open(&dir.path().join("tally.db"), &[3_u8; 32]).unwrap();
        let now = at(d(2026, 11, 1), 8, 0);
        let project = Project::new("Work", now).unwrap();
        store.insert_project(&project).unwrap();
        let block = Block::new(
            d(2026, 11, 1),
            540,
            600,
            BlockKind::Deep,
            Flexibility::Committed,
            now,
        )
        .unwrap();
        store.insert_block(&block).unwrap();

        let mut open = active("Still open", at(d(2026, 11, 1), 8, 0));
        open.project_id = Some(project.id);
        open.plan(Some(block.id), Some(0), at(d(2026, 11, 1), 8, 0));
        store.insert(&open).unwrap();
        let mut closed = active("Closed early", at(d(2026, 11, 1), 8, 5));
        closed.project_id = Some(project.id);
        closed.plan(Some(block.id), Some(1), at(d(2026, 11, 1), 8, 5));
        store.insert(&closed).unwrap();
        let mut late = active("Closed later", at(d(2026, 11, 1), 8, 10));
        late.project_id = Some(project.id);
        late.plan(Some(block.id), Some(2), at(d(2026, 11, 1), 8, 10));
        store.insert(&late).unwrap();

        for task in [&open, &closed, &late] {
            store
                .append(&task_planned(
                    task.id,
                    at(d(2026, 11, 1), 8, 0),
                    Some(block.id),
                ))
                .unwrap();
        }
        closed.complete(at(d(2026, 11, 1), 12, 0)).unwrap();
        store.update(&closed).unwrap();
        late.complete(at(d(2026, 11, 3), 12, 0)).unwrap();
        store.update(&late).unwrap();
        store
            .append(&event(
                EventKind::Completed,
                at(d(2026, 11, 1), 12, 0),
                Some(closed.id),
                None,
            ))
            .unwrap();
        store
            .append(&event(
                EventKind::Completed,
                at(d(2026, 11, 3), 12, 0),
                Some(late.id),
                None,
            ))
            .unwrap();

        let during = invoke(
            &store,
            "day_report",
            json!({ "from": "2026-11-02", "to": "2026-11-02" }),
        );
        assert_eq!(
            during["carryover"], 2,
            "the task completed after `to` still counts; the one completed before does not"
        );
        let after = invoke(
            &store,
            "day_report",
            json!({ "from": "2026-11-04", "to": "2026-11-04" }),
        );
        assert_eq!(
            after["carryover"], 1,
            "the task completed by `to` is excluded; the open one remains"
        );
    }

    #[test]
    fn wip_peak_uses_events_and_ends_at_delegation() {
        let dir = tempfile::tempdir().unwrap();
        let store = TaskStore::open(&dir.path().join("tally.db"), &[8_u8; 32]).unwrap();
        let first = TaskId::new();
        let second = TaskId::new();
        for event in [
            event(
                EventKind::Started,
                at(d(2026, 12, 1), 9, 0),
                Some(first),
                None,
            ),
            event(
                EventKind::Delegated,
                at(d(2026, 12, 1), 10, 0),
                Some(first),
                None,
            ),
            event(
                EventKind::Completed,
                at(d(2026, 12, 1), 11, 0),
                Some(first),
                None,
            ),
            event(
                EventKind::Started,
                at(d(2026, 12, 1), 10, 0),
                Some(second),
                None,
            ),
            event(
                EventKind::Completed,
                at(d(2026, 12, 1), 10, 30),
                Some(second),
                None,
            ),
        ] {
            store.append(&event).unwrap();
        }

        let report = invoke(
            &store,
            "day_report",
            json!({ "from": "2026-12-01", "to": "2026-12-01" }),
        );
        assert_eq!(
            report["wip_peak"], 1,
            "the delegated interval ends at delegation, so it never overlaps the second task"
        );
    }

    #[test]
    fn wip_peak_does_not_count_the_waiting_gap_after_resume() {
        let dir = tempfile::tempdir().unwrap();
        let store = TaskStore::open(&dir.path().join("tally.db"), &[5_u8; 32]).unwrap();
        let resumed = TaskId::new();
        let gap = TaskId::new();
        let mut resumed_event = event(
            EventKind::Resumed,
            at(d(2026, 12, 1), 10, 30),
            Some(resumed),
            None,
        );
        resumed_event.after = Some(json!({
            "started_at": at(d(2026, 12, 1), 9, 0).to_string(),
        }));
        for event in [
            event(
                EventKind::Started,
                at(d(2026, 12, 1), 9, 0),
                Some(resumed),
                None,
            ),
            event(
                EventKind::Delegated,
                at(d(2026, 12, 1), 10, 0),
                Some(resumed),
                None,
            ),
            resumed_event,
            event(
                EventKind::Completed,
                at(d(2026, 12, 1), 12, 0),
                Some(resumed),
                None,
            ),
            event(
                EventKind::Started,
                at(d(2026, 12, 1), 10, 0),
                Some(gap),
                None,
            ),
            event(
                EventKind::Completed,
                at(d(2026, 12, 1), 10, 30),
                Some(gap),
                None,
            ),
        ] {
            store.append(&event).unwrap();
        }

        let report = invoke(
            &store,
            "day_report",
            json!({ "from": "2026-12-01", "to": "2026-12-01" }),
        );
        assert_eq!(
            report["wip_peak"], 1,
            "the wait between delegation and resume is not an active interval"
        );
    }

    #[test]
    fn carryover_includes_held_resolved_assignments() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = TaskStore::open(&dir.path().join("tally.db"), &[7_u8; 32]).unwrap();
        let now = at(d(2026, 11, 1), 8, 0);
        let task = active("Deferred from the held lane", now);
        store.insert(&task).unwrap();

        let mut held = event(
            EventKind::HeldResolved,
            at(d(2026, 11, 1), 10, 0),
            Some(task.id),
            Some("defer"),
        );
        held.after = Some(json!({
            "action": "defer",
            "assignments": [{
                "task_id": task.id.to_string(),
                "block_id": BlockId::new().to_string(),
                "planned_order": 0,
            }],
        }));
        store.append(&held).unwrap();

        let report = invoke(
            &store,
            "day_report",
            json!({ "from": "2026-11-02", "to": "2026-11-02" }),
        );
        assert_eq!(
            report["carryover"], 1,
            "a held defer is a plan even without TaskPlanned or PlanAccepted"
        );
    }

    #[test]
    fn carryover_excludes_delegated_work() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = TaskStore::open(&dir.path().join("tally.db"), &[6_u8; 32]).unwrap();
        let now = at(d(2026, 11, 1), 8, 0);
        let person = Person::new("Priya", None, now).unwrap();
        store.insert_person(&person).unwrap();
        let mut task = active("Delegated carryover", now);
        task.delegate(
            person.id,
            d(2026, 11, 3),
            d(2026, 11, 2),
            at(d(2026, 11, 2), 9, 0),
        )
        .unwrap();
        store.insert(&task).unwrap();
        store
            .append(&task_planned(
                task.id,
                at(d(2026, 11, 1), 8, 0),
                Some(BlockId::new()),
            ))
            .unwrap();
        store
            .append(&event(
                EventKind::Delegated,
                at(d(2026, 11, 2), 9, 0),
                Some(task.id),
                None,
            ))
            .unwrap();

        let report = invoke(
            &store,
            "day_report",
            json!({ "from": "2026-11-03", "to": "2026-11-03" }),
        );
        assert_eq!(
            report["carryover"], 0,
            "delegation is an exit; waiting work is not active carryover"
        );
    }

    #[test]
    fn carryover_counts_a_resumed_task_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = TaskStore::open(&dir.path().join("tally.db"), &[5_u8; 32]).unwrap();
        let now = at(d(2026, 11, 1), 8, 0);
        let person = Person::new("Priya", None, now).unwrap();
        store.insert_person(&person).unwrap();
        let mut task = active("Delegated then resumed", now);
        task.delegate(
            person.id,
            d(2026, 11, 2),
            d(2026, 11, 1),
            at(d(2026, 11, 1), 10, 0),
        )
        .unwrap();
        task.resume(at(d(2026, 11, 1), 11, 0)).unwrap();
        store.insert(&task).unwrap();
        store
            .append(&task_planned(
                task.id,
                at(d(2026, 11, 1), 8, 0),
                Some(BlockId::new()),
            ))
            .unwrap();
        store
            .append(&event(
                EventKind::Delegated,
                at(d(2026, 11, 1), 10, 0),
                Some(task.id),
                None,
            ))
            .unwrap();
        store
            .append(&event(
                EventKind::Resumed,
                at(d(2026, 11, 1), 11, 0),
                Some(task.id),
                None,
            ))
            .unwrap();

        let report = invoke(
            &store,
            "day_report",
            json!({ "from": "2026-11-02", "to": "2026-11-02" }),
        );
        assert_eq!(
            report["carryover"], 1,
            "a resumed task is active and open again"
        );
    }

    #[test]
    fn follow_up_skips_a_pair_with_a_resume_between() {
        let dir = tempfile::tempdir().unwrap();
        let store = TaskStore::open(&dir.path().join("tally.db"), &[4_u8; 32]).unwrap();
        let task = TaskId::new();
        for event in [
            event(
                EventKind::Delegated,
                at(d(2026, 12, 1), 9, 0),
                Some(task),
                None,
            ),
            event(
                EventKind::Resumed,
                at(d(2026, 12, 1), 10, 0),
                Some(task),
                None,
            ),
            event(
                EventKind::Completed,
                at(d(2026, 12, 2), 10, 0),
                Some(task),
                None,
            ),
        ] {
            store.append(&event).unwrap();
        }

        let report = invoke(
            &store,
            "diagnostics",
            json!({ "from": "2026-12-01", "to": "2026-12-02" }),
        );
        assert_eq!(report["follow_up"]["tasks"], 0);
        assert!(report["follow_up"]["median_days"].is_null());
    }

    #[test]
    fn wip_peak_keeps_an_undone_task_open() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = TaskStore::open(&dir.path().join("tally.db"), &[3_u8; 32]).unwrap();
        let mut restored = active("Undone completion", at(d(2026, 12, 1), 8, 0));
        restored.started_at = Some(at(d(2026, 12, 1), 9, 0));
        store.insert(&restored).unwrap();
        let mut other = active("Second stint", at(d(2026, 12, 1), 8, 0));
        other.started_at = Some(at(d(2026, 12, 1), 10, 30));
        other.complete(at(d(2026, 12, 1), 11, 0)).unwrap();
        store.insert(&other).unwrap();

        for event in [
            event(
                EventKind::Started,
                at(d(2026, 12, 1), 9, 0),
                Some(restored.id),
                None,
            ),
            event(
                EventKind::Completed,
                at(d(2026, 12, 1), 10, 0),
                Some(restored.id),
                None,
            ),
            event(
                EventKind::Undone,
                at(d(2026, 12, 1), 10, 15),
                Some(restored.id),
                None,
            ),
            event(
                EventKind::Started,
                at(d(2026, 12, 1), 10, 30),
                Some(other.id),
                None,
            ),
            event(
                EventKind::Completed,
                at(d(2026, 12, 1), 11, 0),
                Some(other.id),
                None,
            ),
        ] {
            store.append(&event).unwrap();
        }

        let report = invoke(
            &store,
            "day_report",
            json!({ "from": "2026-12-01", "to": "2026-12-01" }),
        );
        assert_eq!(
            report["wip_peak"], 2,
            "an undone completion keeps its stint open, so it overlaps the later task"
        );
    }

    #[test]
    fn wip_peak_ignores_a_resume_that_never_started() {
        let dir = tempfile::tempdir().unwrap();
        let store = TaskStore::open(&dir.path().join("tally.db"), &[1_u8; 32]).unwrap();
        let unstarted = TaskId::new();
        let other = TaskId::new();
        let mut resumed = event(
            EventKind::Resumed,
            at(d(2026, 12, 1), 10, 45),
            Some(unstarted),
            None,
        );
        resumed.after = Some(json!({ "started_at": null }));
        for event in [
            event(
                EventKind::Delegated,
                at(d(2026, 12, 1), 10, 0),
                Some(unstarted),
                None,
            ),
            resumed,
            event(
                EventKind::Started,
                at(d(2026, 12, 1), 10, 30),
                Some(other),
                None,
            ),
            event(
                EventKind::Completed,
                at(d(2026, 12, 1), 11, 0),
                Some(other),
                None,
            ),
        ] {
            store.append(&event).unwrap();
        }

        let report = invoke(
            &store,
            "day_report",
            json!({ "from": "2026-12-01", "to": "2026-12-01" }),
        );
        assert_eq!(
            report["wip_peak"], 1,
            "resuming never-started work must not open a stint"
        );
    }

    #[test]
    fn survival_ignores_moved_blocks_outside_the_range() {
        let dir = tempfile::tempdir().unwrap();
        let store = TaskStore::open(&dir.path().join("tally.db"), &[2_u8; 32]).unwrap();
        let block = Block::new(
            d(2026, 12, 1),
            540,
            600,
            BlockKind::Deep,
            Flexibility::Committed,
            at(d(2026, 12, 1), 8, 0),
        )
        .unwrap();
        store.insert_block(&block).unwrap();
        let mut moved = event(EventKind::BlockMoved, at(d(2026, 12, 1), 15, 0), None, None);
        moved.after = Some(json!({ "id": BlockId::new().to_string() }));
        store.append(&moved).unwrap();

        let report = invoke(
            &store,
            "diagnostics",
            json!({ "from": "2026-12-01", "to": "2026-12-01" }),
        );
        assert_eq!(report["plan_survival"]["blocks"], 1);
        assert_eq!(
            report["plan_survival"]["blocks_moved"], 0,
            "an out-of-range block id cannot lower survival"
        );
        assert_eq!(report["plan_survival"]["survival"], 1.0);
    }

    #[test]
    fn carryover_revives_an_undone_completion() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = TaskStore::open(&dir.path().join("tally.db"), &[7_u8; 32]).unwrap();
        let task = active("Completed then undone", at(d(2026, 12, 1), 8, 0));
        store.insert(&task).unwrap();
        store
            .append(&task_planned(
                task.id,
                at(d(2026, 12, 1), 8, 0),
                Some(BlockId::new()),
            ))
            .unwrap();
        for event in [
            event(
                EventKind::Completed,
                at(d(2026, 12, 2), 10, 0),
                Some(task.id),
                None,
            ),
            event(
                EventKind::Undone,
                at(d(2026, 12, 2), 10, 30),
                Some(task.id),
                None,
            ),
        ] {
            store.append(&event).unwrap();
        }

        let report = invoke(
            &store,
            "day_report",
            json!({ "from": "2026-12-03", "to": "2026-12-07" }),
        );
        assert_eq!(
            report["carryover"], 1,
            "the current non-terminal row revives an undone completion"
        );
    }

    #[test]
    fn carryover_drops_a_deleted_capture() {
        let dir = tempfile::tempdir().unwrap();
        let store = TaskStore::open(&dir.path().join("tally.db"), &[6_u8; 32]).unwrap();
        let ghost = TaskId::new();
        store
            .append(&task_planned(
                ghost,
                at(d(2026, 12, 1), 8, 0),
                Some(BlockId::new()),
            ))
            .unwrap();

        let report = invoke(
            &store,
            "day_report",
            json!({ "from": "2026-12-03", "to": "2026-12-07" }),
        );
        assert_eq!(
            report["carryover"], 0,
            "an undone capture deleted the row, so the event alone does not carry over"
        );
    }

    #[test]
    fn carryover_excludes_a_completion_before_to() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = TaskStore::open(&dir.path().join("tally.db"), &[5_u8; 32]).unwrap();
        let mut task = active("Completed before to", at(d(2026, 12, 1), 8, 0));
        task.complete(at(d(2026, 12, 2), 10, 0)).unwrap();
        store.insert(&task).unwrap();
        store
            .append(&task_planned(
                task.id,
                at(d(2026, 12, 1), 8, 0),
                Some(BlockId::new()),
            ))
            .unwrap();
        store
            .append(&event(
                EventKind::Completed,
                at(d(2026, 12, 2), 10, 0),
                Some(task.id),
                None,
            ))
            .unwrap();

        let report = invoke(
            &store,
            "day_report",
            json!({ "from": "2026-12-03", "to": "2026-12-07" }),
        );
        assert_eq!(
            report["carryover"], 0,
            "a terminal row closed before `to` is not carryover"
        );
    }

    #[test]
    fn range_cap_counts_inclusive_dates() {
        let (_dir, store, _fixture) = fixture();
        let service = ToolService::new(&store, "unused-mcp-audit.log");
        let context = context();
        let longest = service.invoke(
            "day_report",
            &json!({ "from": "2026-01-01", "to": "2027-01-01" }),
            &context,
        );
        assert!(longest.is_ok(), "366 inclusive dates are allowed");

        let error = service
            .invoke(
                "day_report",
                &json!({ "from": "2026-01-01", "to": "2027-01-02" }),
                &context,
            )
            .unwrap_err();
        assert!(
            error.message().contains("366") && error.message().contains("inclusive"),
            "{error}"
        );
    }

    #[test]
    fn an_undone_completion_disappears_from_terminal_counts() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = TaskStore::open(&dir.path().join("tally.db"), &[2_u8; 32]).unwrap();
        let mut task = active("Finish then undo", at(d(2026, 12, 1), 8, 0));
        task.started_at = Some(at(d(2026, 12, 1), 9, 0));
        task.complete(at(d(2026, 12, 1), 10, 0)).unwrap();
        store.insert(&task).unwrap();
        store
            .append(&event(
                EventKind::Completed,
                at(d(2026, 12, 1), 10, 0),
                Some(task.id),
                None,
            ))
            .unwrap();

        let day = json!({ "from": "2026-12-01", "to": "2026-12-01" });
        assert_eq!(
            invoke(&store, "day_report", day.clone())["counts"]["completed"],
            1
        );
        assert_eq!(
            invoke(&store, "completion_history", day.clone())["totals"]["completed"],
            1
        );

        task.state = State::Active;
        task.completed_at = None;
        task.updated_at = at(d(2026, 12, 1), 11, 0);
        store.update(&task).unwrap();
        store
            .append(&event(
                EventKind::Undone,
                at(d(2026, 12, 1), 11, 0),
                Some(task.id),
                None,
            ))
            .unwrap();

        assert_eq!(
            invoke(&store, "day_report", day.clone())["counts"]["completed"],
            0,
            "terminal counts read current rows, so undo removes the completion"
        );
        assert_eq!(
            invoke(&store, "completion_history", day)["totals"]["completed"],
            0
        );
    }

    #[test]
    fn list_tasks_filters_and_paginates_without_notes() {
        let (_dir, store, fixture) = fixture();
        let all = invoke(&store, "list_tasks", json!({}));
        assert_eq!(all["total"], fixture.task_count);
        assert_eq!(all["count"], fixture.task_count);
        assert_eq!(all["tasks"].as_array().unwrap().len(), fixture.task_count);
        for task in all["tasks"].as_array().unwrap() {
            assert!(
                task.get("notes").is_none(),
                "notes must be withheld: {task}"
            );
        }

        assert_eq!(
            invoke(&store, "list_tasks", json!({ "state": "waiting" }))["total"],
            3
        );
        assert_eq!(
            invoke(
                &store,
                "list_tasks",
                json!({ "project_id": fixture.work.to_string() })
            )["total"],
            8
        );
        assert_eq!(
            invoke(
                &store,
                "list_tasks",
                json!({ "person_id": fixture.priya.to_string() })
            )["total"],
            2
        );
        assert_eq!(
            invoke(&store, "list_tasks", json!({ "priority": 1 }))["total"],
            1
        );
        assert_eq!(
            invoke(&store, "list_tasks", json!({ "kind": "deep" }))["total"],
            4
        );

        let window = invoke(
            &store,
            "list_tasks",
            json!({ "from": "2026-12-01", "to": "2026-12-02" }),
        );
        assert_eq!(window["total"], 2, "due_on or deadline_on inside the range");

        let page = invoke(&store, "list_tasks", json!({ "limit": 2, "offset": 1 }));
        assert_eq!(page["total"], fixture.task_count);
        assert_eq!(page["tasks"].as_array().unwrap().len(), 2);
        assert_eq!(page["limit"], 2);
        assert_eq!(page["offset"], 1);
        let beyond = invoke(&store, "list_tasks", json!({ "offset": 100 }));
        assert_eq!(beyond["count"], 0);
        assert_eq!(beyond["total"], fixture.task_count);
    }

    #[test]
    fn list_tasks_hides_future_snoozes_unless_asked() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = TaskStore::open(&dir.path().join("tally.db"), &[9_u8; 32]).unwrap();
        let now = at(d(2026, 12, 1), 9, 0);
        let mut task = active("Snoozed away", now);
        task.snooze(now, at(d(2026, 12, 4), 9, 0)).unwrap();
        store.insert(&task).unwrap();

        let hidden = invoke(&store, "list_tasks", json!({}));
        assert_eq!(hidden["total"], 0, "future snoozes are hidden by default");
        assert_eq!(hidden["filters"]["include_snoozed"], false);

        let shown = invoke(&store, "list_tasks", json!({ "include_snoozed": true }));
        assert_eq!(shown["total"], 1);
        assert_eq!(shown["filters"]["include_snoozed"], true);
        assert_eq!(
            shown["tasks"][0]["snooze_until"], "2026-12-04T09:00:00Z",
            "the summary exposes snooze_until"
        );
    }

    #[test]
    fn list_tasks_hides_upcoming_unless_include_snoozed() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = TaskStore::open(&dir.path().join("tally.db"), &[9_u8; 32]).unwrap();
        let now = at(d(2026, 12, 1), 9, 0);
        // The context's local today is 2026-12-03.
        let mut upcoming = active("Water the plants", now);
        upcoming.due_on = Some(d(2026, 12, 4));
        upcoming.recurrence = Some(tally_core::Recurrence::EveryDays(3));
        upcoming.recur_anchor = upcoming.due_on;
        upcoming.series_id = Some(upcoming.id);
        store.insert(&upcoming).unwrap();
        let mut due = upcoming.clone();
        due.id = TaskId::new();
        due.title = "Feed the cat".into();
        due.due_on = Some(d(2026, 12, 3));
        due.recur_anchor = due.due_on;
        store.insert(&due).unwrap();
        let mut later = active("File the taxes", now);
        later.due_on = Some(d(2026, 12, 4));
        store.insert(&later).unwrap();

        let hidden = invoke(&store, "list_tasks", json!({}));
        assert_eq!(hidden["total"], 2, "the upcoming copy is hidden: {hidden}");
        let titles: Vec<&str> = hidden["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|task| task["title"].as_str().unwrap())
            .collect();
        assert!(!titles.contains(&"Water the plants"), "{titles:?}");

        let shown = invoke(&store, "list_tasks", json!({ "include_snoozed": true }));
        assert_eq!(shown["total"], 3);
    }

    #[test]
    fn day_plan_leaves_upcoming_copies_out_of_not_planned() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = TaskStore::open(&dir.path().join("tally.db"), &[9_u8; 32]).unwrap();
        let now = at(d(2026, 12, 1), 9, 0);
        // The context's local today is 2026-12-03.
        let mut upcoming = active("Water the plants", now);
        upcoming.due_on = Some(d(2026, 12, 4));
        upcoming.recurrence = Some(tally_core::Recurrence::EveryDays(3));
        upcoming.recur_anchor = upcoming.due_on;
        upcoming.series_id = Some(upcoming.id);
        store.insert(&upcoming).unwrap();
        let mut due = upcoming.clone();
        due.id = TaskId::new();
        due.title = "Feed the cat".into();
        due.due_on = Some(d(2026, 12, 3));
        due.recur_anchor = due.due_on;
        store.insert(&due).unwrap();
        let mut later = active("File the taxes", now);
        later.due_on = Some(d(2026, 12, 4));
        store.insert(&later).unwrap();

        let plan = invoke(&store, "day_plan", json!({ "date": "2026-12-03" }));
        let mut titles: Vec<&str> = plan["not_planned"]
            .as_array()
            .unwrap()
            .iter()
            .map(|task| task["title"].as_str().unwrap())
            .collect();
        titles.sort_unstable();
        assert_eq!(
            titles,
            ["Feed the cat", "File the taxes"],
            "the upcoming copy is not plannable yet: {plan}"
        );
        assert_eq!(plan["not_planned_total"], 2, "{plan}");
    }

    #[test]
    fn get_task_withholds_notes_unless_asked() {
        let (_dir, store, fixture) = fixture();
        let plain = invoke(
            &store,
            "get_task",
            json!({ "id": fixture.secret.to_string() }),
        );
        let task = &plain["task"];
        assert_eq!(task["title"], "Write migration plan");
        assert!(task.get("notes").is_none());
        assert_eq!(task["estimate_min"], 90);
        assert!(task["created_at"].is_string());
        assert!(task["updated_at"].is_string());

        let with_notes = invoke(
            &store,
            "get_task",
            json!({ "id": fixture.secret.to_string(), "include_notes": true }),
        );
        assert_eq!(with_notes["task"]["notes"], "SECRET NOTE ALPHA");

        let missing = ToolService::new(&store, "unused-mcp-audit.log")
            .invoke(
                "get_task",
                &json!({ "id": TaskId::new().to_string() }),
                &context(),
            )
            .unwrap_err();
        assert!(missing.message().contains("not found"), "{missing}");
    }

    #[test]
    fn search_matches_titles_and_notes_and_returns_a_small_shape() {
        let (_dir, store, _fixture) = fixture();
        let hit = invoke(&store, "search_tasks", json!({ "query": "MIGRATION" }));
        assert_eq!(hit["count"], 1);
        let matches = hit["matches"].as_array().unwrap();
        let mut keys: Vec<&str> = matches[0]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["id", "project_id", "state", "title"]);

        let notes_only = invoke(&store, "search_tasks", json!({ "query": "note alpha" }));
        assert_eq!(notes_only["count"], 1, "notes are searched");
        let notes_hit = &notes_only["matches"][0];
        assert!(
            notes_hit.get("notes").is_none(),
            "note text is never returned"
        );
        assert!(
            !notes_hit.to_string().to_lowercase().contains("note alpha"),
            "the note text must not leak into the payload"
        );
        assert_eq!(
            invoke(&store, "search_tasks", json!({ "query": "priya" }))["count"],
            2
        );
        let limited = invoke(&store, "search_tasks", json!({ "query": "a", "limit": 1 }));
        assert_eq!(limited["matches"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn day_report_aggregates_blocks_events_and_carryover() {
        let (_dir, store, fixture) = fixture();
        let report = invoke(
            &store,
            "day_report",
            json!({ "from": "2026-12-01", "to": "2026-12-07" }),
        );
        assert_eq!(report["planned_minutes"]["total"], 180);
        assert_eq!(report["planned_minutes"]["by_kind"]["deep"], 120);
        assert_eq!(report["planned_minutes"]["by_kind"]["reactive"], 60);
        assert_eq!(report["planned_minutes"]["by_kind"]["admin"], 0);
        let by_project = report["planned_minutes"]["by_project"].as_array().unwrap();
        assert_eq!(by_project.len(), 2);
        assert_eq!(by_project[0]["project_id"], fixture.work.to_string());
        assert_eq!(by_project[0]["minutes"], 120);
        assert!(by_project[1]["project_id"].is_null());
        assert_eq!(by_project[1]["minutes"], 60);
        assert_eq!(report["counts"]["completed"], 2);
        assert_eq!(report["counts"]["dropped"], 1);
        assert_eq!(report["counts"]["snoozed"], 1);
        assert_eq!(report["counts"]["held_resolved"], 3);
        assert_eq!(report["wip_peak"], 2);
        assert_eq!(report["carryover"], 1);
        assert!(report["generated_at"].is_string());
        assert_eq!(report["filters"]["from"], "2026-12-01");

        let empty = invoke(
            &store,
            "day_report",
            json!({ "from": "2030-01-01", "to": "2030-01-02" }),
        );
        assert_eq!(empty["planned_minutes"]["total"], 0);
        assert_eq!(empty["counts"]["completed"], 0);
        assert_eq!(empty["counts"]["held_resolved"], 0);
        assert_eq!(empty["wip_peak"], 0);
    }

    #[test]
    fn waiting_report_groups_people_and_ages_chases() {
        let (_dir, store, _fixture) = fixture();
        let report = invoke(&store, "waiting_report", json!({}));
        let people = report["by_person"].as_array().unwrap();
        assert_eq!(people.len(), 2);
        assert_eq!(people[0]["person_name"], "Priya");
        assert_eq!(people[0]["count"], 2);
        assert_eq!(people[0]["due_count"], 1);
        assert_eq!(people[0]["due_today"], 0);
        assert_eq!(people[0]["overdue"], 1);
        assert_eq!(people[0]["oldest_chase"], "2026-12-02");
        assert_eq!(people[1]["person_name"], "Sam");
        assert_eq!(people[1]["count"], 1);
        assert_eq!(people[1]["due_count"], 1);
        assert_eq!(people[1]["due_today"], 1);
        assert_eq!(people[1]["overdue"], 0);
        assert_eq!(report["truncated"], false);

        let items = report["items"].as_array().unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0]["chase_on"], "2026-12-02");
        assert_eq!(items[0]["days_waiting"], 2);
        assert_eq!(items[1]["chase_on"], "2026-12-03");
        assert_eq!(items[1]["days_waiting"], 5);
        assert_eq!(items[2]["chase_on"], "2026-12-05");
        assert_eq!(items[2]["days_waiting"], 0);
        assert!(items.iter().all(|item| item["title"].is_string()));
    }

    #[test]
    fn project_health_counts_and_block_recency() {
        let (_dir, store, _fixture) = fixture();
        let report = invoke(&store, "project_health", json!({}));
        let projects = report["projects"].as_array().unwrap();
        assert_eq!(projects.len(), 2, "archived projects are excluded");
        assert_eq!(projects[0]["project_name"], "Home");
        assert_eq!(projects[0]["open"], 2);
        assert_eq!(projects[0]["overdue"], 1);
        assert_eq!(projects[0]["waiting"], 1);
        assert_eq!(projects[0]["stale_active"], 0);
        assert!(projects[0]["days_since_block"].is_null());
        assert_eq!(projects[1]["project_name"], "Work");
        assert_eq!(projects[1]["open"], 4);
        assert_eq!(projects[1]["overdue"], 2);
        assert_eq!(projects[1]["waiting"], 2);
        assert_eq!(projects[1]["stale_active"], 2);
        assert_eq!(projects[1]["days_since_block"], 2);
        assert_eq!(report["truncated"], false);
    }

    #[test]
    fn completion_history_reports_each_date_in_the_range() {
        let (_dir, store, _fixture) = fixture();
        let report = invoke(
            &store,
            "completion_history",
            json!({ "from": "2026-12-01", "to": "2026-12-03" }),
        );
        let dates = report["dates"].as_array().unwrap();
        assert_eq!(dates.len(), 3);
        assert_eq!(dates[0]["date"], "2026-12-01");
        assert_eq!(dates[0]["created"], 2);
        assert_eq!(dates[1]["date"], "2026-12-02");
        assert_eq!(dates[1]["created"], 2);
        assert_eq!(dates[1]["completed"], 2);
        assert_eq!(dates[1]["dropped"], 1);
        assert_eq!(dates[2]["created"], 1);
        assert_eq!(report["totals"]["created"], 5);
        assert_eq!(report["totals"]["completed"], 2);
        assert_eq!(report["totals"]["dropped"], 1);

        let empty = invoke(
            &store,
            "completion_history",
            json!({ "from": "2030-01-01", "to": "2030-01-02" }),
        );
        assert_eq!(empty["dates"].as_array().unwrap().len(), 2);
        assert_eq!(empty["totals"]["created"], 0);
    }

    #[test]
    fn diagnostics_reports_shares_survival_interruptions_and_latency() {
        let (_dir, store, _fixture) = fixture();
        let report = invoke(
            &store,
            "diagnostics",
            json!({ "from": "2026-12-01", "to": "2026-12-07" }),
        );
        assert_eq!(report["planned"]["total_min"], 180);
        assert_eq!(report["planned"]["deep_min"], 120);
        assert_eq!(report["planned"]["reactive_min"], 60);
        assert_eq!(report["planned"]["deep_share"], 0.6667);
        assert_eq!(report["planned"]["reactive_share"], 0.3333);
        assert_eq!(report["planned"]["admin_share"], 0.0);
        assert_eq!(report["estimate_vs_actual"]["tasks"], 2);
        assert_eq!(report["estimate_vs_actual"]["estimate_min"], 90);
        assert_eq!(report["estimate_vs_actual"]["actual_min"], 180.0);
        assert_eq!(report["estimate_vs_actual"]["variance_min"], 90.0);
        assert_eq!(report["plan_survival"]["blocks"], 2);
        assert_eq!(report["plan_survival"]["blocks_moved"], 1);
        assert_eq!(report["plan_survival"]["survival"], 0.5);
        assert_eq!(report["interruptions"]["held_arrived"], 1);
        assert_eq!(report["interruptions"]["held_resolved"], 3);
        assert_eq!(report["interruptions"]["defer"], 1);
        assert_eq!(report["interruptions"]["swap"], 1);
        assert_eq!(report["interruptions"]["dismiss"], 1);
        assert!(report["interruptions"].get("rate").is_none());
        assert_eq!(report["follow_up"]["tasks"], 1);
        assert_eq!(report["follow_up"]["median_days"], 2.02);

        let empty = invoke(
            &store,
            "diagnostics",
            json!({ "from": "2030-01-01", "to": "2030-01-02" }),
        );
        assert_eq!(empty["planned"]["total_min"], 0);
        assert!(empty["planned"]["deep_share"].is_null());
        assert!(empty["planned"]["reactive_share"].is_null());
        assert!(empty["planned"]["admin_share"].is_null());
        assert_eq!(empty["plan_survival"]["blocks"], 0);
        assert!(empty["plan_survival"]["survival"].is_null());
        assert!(empty["follow_up"]["median_days"].is_null());
    }

    #[test]
    fn audit_lines_record_metadata_but_never_task_text() {
        let (dir, store, fixture) = fixture();
        let log = dir.path().join("mcp-audit.log");
        let service = ToolService::new(&store, &log);
        let context = context();
        assert!(
            !service.call("list_tasks", &json!({}), &context)["isError"]
                .as_bool()
                .unwrap()
        );
        let search = service.call("search_tasks", &json!({ "query": "MIGRATION" }), &context);
        assert!(!search["isError"].as_bool().unwrap());
        let search_payload: Value =
            serde_json::from_str(search["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(
            search_payload["filters"]["query"], "MIGRATION",
            "the response echoes the search query in filters"
        );
        assert!(
            !service.call(
                "get_task",
                &json!({ "id": fixture.secret.to_string(), "include_notes": true }),
                &context
            )["isError"]
                .as_bool()
                .unwrap()
        );
        let unknown = service.call("not_a_tool", &json!({}), &context);
        assert_eq!(unknown["isError"], true);

        let text = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 4);
        let entries: Vec<Value> = lines
            .iter()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        for entry in &entries {
            assert!(entry["at"].is_string());
            assert!(entry["tool"].is_string());
            assert!(entry["filters"].is_object());
            assert!(entry["rows"].is_u64());
        }
        assert_eq!(
            entries[3]["tool"], "unknown_tool",
            "unknown tool names are normalized in the audit log"
        );
        for forbidden in ["SECRET NOTE", "Write migration plan", "MIGRATION", "Priya"] {
            assert!(
                !text.contains(forbidden),
                "the audit log must not contain {forbidden:?}: {text}"
            );
        }
    }

    #[test]
    fn malformed_arguments_are_tool_errors_and_do_not_crash() {
        let (dir, store, _fixture) = fixture();
        let service = ToolService::new(&store, dir.path().join("mcp-audit.log"));
        let context = context();
        let cases = [
            ("list_tasks", json!({ "limit": 0 })),
            ("list_tasks", json!({ "limit": 501 })),
            ("list_tasks", json!({ "offset": -1 })),
            ("list_tasks", json!({ "priority": 9 })),
            ("list_tasks", json!({ "state": "bogus" })),
            ("list_tasks", json!({ "kind": "bogus" })),
            ("list_tasks", json!({ "from": "nope" })),
            ("list_tasks", json!({ "project_id": "nope" })),
            ("list_tasks", json!({ "bogus": 1 })),
            (
                "list_tasks",
                json!({ "from": "2026-12-05", "to": "2026-12-01" }),
            ),
            (
                "list_tasks",
                json!({ "from": "2000-01-01", "to": "2030-01-01" }),
            ),
            ("get_task", json!({})),
            ("get_task", json!({ "id": "not-a-ulid" })),
            ("get_task", json!({ "id": "not-a-ulid", "bogus": true })),
            ("search_tasks", json!({})),
            ("search_tasks", json!({ "query": "   " })),
            ("search_tasks", json!({ "query": "x", "limit": 999 })),
            ("search_tasks", json!({ "query": "x", "offset": 1 })),
            ("day_report", json!({ "from": "2026-12-01" })),
            (
                "day_report",
                json!({ "from": "2026-12-05", "to": "2026-12-01" }),
            ),
            (
                "day_report",
                json!({ "from": "2000-01-01", "to": "2030-01-01" }),
            ),
            (
                "completion_history",
                json!({ "from": "nope", "to": "2026-12-01" }),
            ),
            (
                "completion_history",
                json!({ "from": "2000-01-01", "to": "2030-01-01" }),
            ),
            ("diagnostics", json!({ "from": "2026-12-01" })),
            (
                "diagnostics",
                json!({ "from": "2000-01-01", "to": "2030-01-01" }),
            ),
            ("waiting_report", json!([])),
            ("waiting_report", json!({ "bogus": true })),
            ("project_health", json!({ "bogus": true })),
            ("does_not_exist", json!({})),
        ];
        for (name, arguments) in &cases {
            let result = service.call(name, arguments, &context);
            assert_eq!(
                result["isError"], true,
                "{name} {arguments} must be a tool error: {result}"
            );
        }
        let valid = service.call("list_tasks", &json!({ "limit": 1 }), &context);
        assert_eq!(valid["isError"], false);
        let lines = std::fs::read_to_string(dir.path().join("mcp-audit.log"))
            .unwrap()
            .lines()
            .count();
        assert_eq!(lines, cases.len() + 1, "every call is audited");
    }

    #[test]
    fn waiting_report_caps_items_and_flags_truncation() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = TaskStore::open(&dir.path().join("tally.db"), &[2_u8; 32]).unwrap();
        let now = at(d(2026, 12, 1), 9, 0);
        let person = Person::new("Priya", None, now).unwrap();
        store.insert_person(&person).unwrap();
        for index in 0..=REPORT_ROW_CAP {
            let mut task = Task::new(&format!("Waiting {index}"), now).unwrap();
            task.delegate(person.id, d(2026, 12, 2), d(2026, 12, 2), now)
                .unwrap();
            store.insert(&task).unwrap();
        }

        let report = invoke(&store, "waiting_report", json!({}));
        assert_eq!(report["truncated"], true);
        assert_eq!(
            report["items"].as_array().unwrap().len(),
            REPORT_ROW_CAP,
            "items are capped"
        );
        assert_eq!(
            report["by_person"][0]["count"],
            REPORT_ROW_CAP + 1,
            "aggregates still see every waiting task"
        );
    }

    #[test]
    fn project_health_caps_the_project_list() {
        let dir = tempfile::tempdir().unwrap();
        let store = TaskStore::open(&dir.path().join("tally.db"), &[1_u8; 32]).unwrap();
        let now = at(d(2026, 12, 1), 9, 0);
        for index in 0..=REPORT_ROW_CAP {
            let project = Project::new(&format!("P{index:04}"), now).unwrap();
            store.insert_project(&project).unwrap();
        }

        let report = invoke(&store, "project_health", json!({}));
        assert_eq!(report["truncated"], true);
        assert_eq!(report["projects"].as_array().unwrap().len(), REPORT_ROW_CAP);
    }

    #[test]
    fn report_dates_use_the_local_zone_across_midnight() {
        let (_dir, store, _fixture) = fixture();
        let zone = jiff::tz::TimeZone::fixed(jiff::tz::offset(13));
        let context = ToolContext {
            now: at(d(2026, 12, 2), 12, 0),
            today: d(2026, 12, 3),
            zone,
        };
        assert_eq!(
            context.date_of(context.now),
            context.today,
            "the sampled instant and today use the same +13 zone"
        );
        let service = ToolService::new(&store, "unused-mcp-audit.log");
        let dropped = at(d(2026, 12, 2), 11, 0);
        assert_eq!(
            context.date_of(dropped),
            d(2026, 12, 3),
            "11:00 UTC is midnight the next day at +13"
        );

        let day_two = service
            .invoke(
                "completion_history",
                &json!({ "from": "2026-12-02", "to": "2026-12-02" }),
                &context,
            )
            .unwrap()
            .payload;
        assert_eq!(
            day_two["totals"]["dropped"], 0,
            "the drop belongs to the local next day"
        );

        let day_three = service
            .invoke(
                "completion_history",
                &json!({ "from": "2026-12-03", "to": "2026-12-03" }),
                &context,
            )
            .unwrap()
            .payload;
        assert_eq!(day_three["totals"]["dropped"], 1);
    }

    #[test]
    fn start_of_day_uses_the_first_valid_instant_in_a_dst_gap() {
        let zone = jiff::tz::TimeZone::get("America/Sao_Paulo").unwrap();
        let day = d(2018, 11, 4);
        let first_valid = day
            .at(1, 0, 0, 0)
            .to_zoned_datetime(zone.clone())
            .unwrap()
            .timestamp();
        let context = ToolContext {
            now: first_valid,
            today: day,
            zone,
        };

        assert_eq!(
            context.start_of_day(day),
            first_valid,
            "midnight does not exist that day; the first valid instant is 01:00"
        );
    }

    #[cfg(unix)]
    #[test]
    fn audit_files_and_folders_are_owner_only() {
        use std::os::unix::fs::PermissionsExt as _;

        let (dir, store, _fixture) = fixture();
        let folder = dir.path().join("Tally");
        let log = folder.join("mcp-audit.log");
        let service = ToolService::new(&store, &log);
        let context = context();
        assert_eq!(
            service.call("list_tasks", &json!({}), &context)["isError"],
            false
        );

        assert_eq!(
            std::fs::metadata(&log).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }

    #[test]
    fn payload_shapes_are_snapshotted() {
        let (_dir, store, fixture) = fixture();
        let service = ToolService::new(&store, "unused-mcp-audit.log");
        let context = context();
        let snap = |name: &str, arguments: Value| {
            let mut payload = service.invoke(name, &arguments, &context).unwrap().payload;
            redact_ids(&mut payload);
            payload
        };

        insta::assert_json_snapshot!(
            "list_tasks",
            snap("list_tasks", json!({ "limit": 1 })),
            { ".generated_at" => "[timestamp]" }
        );
        insta::assert_json_snapshot!(
            "get_task",
            snap(
                "get_task",
                json!({ "id": fixture.secret.to_string(), "include_notes": false })
            ),
            { ".generated_at" => "[timestamp]" }
        );
        insta::assert_json_snapshot!(
            "search_tasks",
            snap("search_tasks", json!({ "query": "priya" })),
            { ".generated_at" => "[timestamp]" }
        );
        insta::assert_json_snapshot!(
            "day_report",
            snap(
                "day_report",
                json!({ "from": "2026-12-01", "to": "2026-12-07" })
            ),
            { ".generated_at" => "[timestamp]" }
        );
        insta::assert_json_snapshot!(
            "waiting_report",
            snap("waiting_report", json!({})),
            { ".generated_at" => "[timestamp]" }
        );
        insta::assert_json_snapshot!(
            "project_health",
            snap("project_health", json!({})),
            { ".generated_at" => "[timestamp]" }
        );
        insta::assert_json_snapshot!(
            "completion_history",
            snap(
                "completion_history",
                json!({ "from": "2026-12-01", "to": "2026-12-03" })
            ),
            { ".generated_at" => "[timestamp]" }
        );
        insta::assert_json_snapshot!(
            "diagnostics",
            snap(
                "diagnostics",
                json!({ "from": "2026-12-01", "to": "2026-12-07" })
            ),
            { ".generated_at" => "[timestamp]" }
        );
    }
}
