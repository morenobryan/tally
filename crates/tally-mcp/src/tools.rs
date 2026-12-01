//! Read-only MCP tools and diagnostic reports.
//!
//! Every handler reads the vault through [`TaskStore`]'s read methods and
//! returns plain JSON with `generated_at` and the normalized filters. Nothing
//! here writes to the database. The only write is the append-only audit line,
//! which records the tool, filters, and row count — never a title or notes.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use jiff::ToSpan as _;
use jiff::tz::TimeZone;
use serde_json::{Map, Value, json};
use tally_core::{
    Block, BlockId, Clock, Event, EventKind, Kind, LocalDate, PersonId, Priority, ProjectId, State,
    SystemClock, Task, TaskId, Timestamp,
};
use tally_store::{StoreError, TaskStore};

/// Maximum rows any list-shaped tool returns in one call.
pub const MAX_LIMIT: usize = 500;
/// Default row count for list-shaped tools.
pub const DEFAULT_LIMIT: usize = 100;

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
}

/// A normalized tool result plus what the audit line needs.
#[derive(Debug, Clone)]
pub struct ToolOutcome {
    /// The JSON payload returned to the client.
    pub payload: Value,
    /// Number of records the call returned.
    pub rows: usize,
    /// Filters with only validated values, safe to append to the audit log.
    pub filters: Value,
}

/// The read-only tool dispatcher.
#[derive(Debug)]
pub struct ToolService<'a> {
    store: &'a TaskStore,
    audit_path: PathBuf,
}

impl<'a> ToolService<'a> {
    /// Builds a dispatcher over `store`, appending audit lines to `audit_path`.
    #[must_use]
    pub fn new(store: &'a TaskStore, audit_path: impl Into<PathBuf>) -> Self {
        Self {
            store,
            audit_path: audit_path.into(),
        }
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
            |outcome| (outcome.filters.clone(), outcome.rows),
        );
        let audit = self.append_audit(name, &filters, rows, context);
        match outcome {
            Ok(outcome) => match audit {
                Ok(()) => tool_success(&outcome.payload),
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
            fs::create_dir_all(parent).map_err(|error| {
                ToolError::new(format!("could not create the audit folder: {error}"))
            })?;
        }
        let line = serde_json::to_string(&json!({
            "at": context.now.to_string(),
            "tool": tool,
            "filters": filters,
            "rows": rows,
        }))
        .map_err(|error| ToolError::new(format!("could not encode the audit line: {error}")))?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.audit_path)
            .map_err(|error| {
                ToolError::new(format!(
                    "could not open the audit log at {}: {error}",
                    self.audit_path.display()
                ))
            })?;
        writeln!(file, "{line}")
            .map_err(|error| ToolError::new(format!("could not append the audit line: {error}")))
    }

    fn list_tasks(
        &self,
        arguments: &Value,
        context: &ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let object = arguments_object(arguments)?;
        let query = ListQuery::parse(object)?;
        let tasks = self.store.all()?;
        let matching: Vec<&Task> = tasks.iter().filter(|task| query.matches(task)).collect();
        let total = matching.len();
        let page: Vec<Value> = matching
            .iter()
            .skip(query.offset)
            .take(query.limit)
            .map(|task| task_summary(task))
            .collect();
        let rows = page.len();
        Ok(ToolOutcome {
            payload: json!({
                "generated_at": context.now.to_string(),
                "filters": query.filters_json(),
                "total": total,
                "count": rows,
                "offset": query.offset,
                "limit": query.limit,
                "tasks": page,
            }),
            rows,
            filters: query.filters_json(),
        })
    }

    fn get_task(&self, arguments: &Value, context: &ToolContext) -> Result<ToolOutcome, ToolError> {
        let object = arguments_object(arguments)?;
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
            filters,
        })
    }

    fn search_tasks(
        &self,
        arguments: &Value,
        context: &ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let object = arguments_object(arguments)?;
        let query = optional_str(object, "query")?
            .map(str::trim)
            .filter(|query| !query.is_empty())
            .ok_or_else(|| ToolError::new("query is required and must not be empty"))?;
        let limit = parse_limit(object)?;
        let needle = query.to_lowercase();
        let tasks = self.store.all()?;
        let matches: Vec<Value> = tasks
            .iter()
            .filter(|task| task.title.to_lowercase().contains(&needle))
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
        let filters = json!({ "query_length": query.chars().count(), "limit": limit });
        Ok(ToolOutcome {
            payload: json!({
                "generated_at": context.now.to_string(),
                "filters": filters,
                "count": rows,
                "limit": limit,
                "matches": matches,
            }),
            rows,
            filters,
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
        let planned = planned_totals(&blocks, &tasks, from, to);

        let mut completed = 0_usize;
        let mut dropped = 0_usize;
        let mut snoozed = 0_usize;
        let mut held_resolved = 0_usize;
        for event in &events {
            if !context.in_range(event.at, from, to) {
                continue;
            }
            match event.kind {
                EventKind::Completed => completed += 1,
                EventKind::Dropped => dropped += 1,
                EventKind::Snoozed => snoozed += 1,
                EventKind::HeldResolved => held_resolved += 1,
                _ => {}
            }
        }

        let by_id: HashMap<BlockId, &Block> =
            blocks.iter().map(|block| (block.id, block)).collect();
        let carryover = tasks
            .iter()
            .filter(|task| task.state == State::Active)
            .filter(|task| {
                task.block_id
                    .and_then(|id| by_id.get(&id))
                    .is_some_and(|block| block.date < from)
            })
            .count();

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
                "carryover": carryover,
            }),
            rows: 1,
            filters,
        })
    }

    fn waiting_report(
        &self,
        arguments: &Value,
        context: &ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let _ = arguments_object(arguments)?;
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
            let due = task.chase_on.is_some_and(|chase| chase <= context.today);
            let days_waiting = task
                .delegated_at
                .map(|at| context.days_waiting(context.date_of(at)));
            let group = groups
                .entry(person_id.to_string())
                .or_insert_with(|| PersonGroup::new(person_id.to_string(), person_name.clone()));
            group.count += 1;
            if due {
                group.due_count += 1;
            }
            if let Some(chase) = task.chase_on {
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
                "by_person": person_rows,
                "items": item_rows,
            }),
            rows,
            filters,
        })
    }

    fn project_health(
        &self,
        arguments: &Value,
        context: &ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let _ = arguments_object(arguments)?;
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
                State::Inbox | State::Active => entry.open += 1,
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
        let rows_count = rows.len();
        let filters = json!({});
        Ok(ToolOutcome {
            payload: json!({
                "generated_at": context.now.to_string(),
                "filters": filters,
                "projects": rows,
            }),
            rows: rows_count,
            filters,
        })
    }

    fn completion_history(
        &self,
        arguments: &Value,
        context: &ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let (from, to) = required_range(arguments)?;
        let tasks = self.store.all()?;
        let events = self.store.events()?;

        let mut days: BTreeMap<LocalDate, DayCounts> = BTreeMap::new();
        let mut date = from;
        loop {
            days.insert(date, DayCounts::default());
            if date == to {
                break;
            }
            date = date.saturating_add(1.days());
        }
        for task in &tasks {
            let created = context.date_of(task.created_at);
            if created >= from && created <= to {
                days.entry(created).or_default().created += 1;
            }
        }
        for event in &events {
            let day = context.date_of(event.at);
            if day < from || day > to {
                continue;
            }
            let entry = days.entry(day).or_default();
            match event.kind {
                EventKind::Completed => entry.completed += 1,
                EventKind::Dropped => entry.dropped += 1,
                _ => {}
            }
        }

        let mut created_total = 0_usize;
        let mut completed_total = 0_usize;
        let mut dropped_total = 0_usize;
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
            filters,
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
        let planned = planned_totals(&blocks, &tasks, from, to);
        let measured = estimate_actual(&tasks, context, from, to);
        let counts = diagnostic_counts(&events, context, from, to);
        let latencies = follow_up_latencies(&events, &tasks, context, from, to);

        let total_planned = planned.total;
        let interruptions = counts.interruptions();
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
                    "deep_share": share(planned.deep, total_planned).map_or(0.0, round4),
                    "reactive_share": share(planned.reactive, total_planned).map_or(0.0, round4),
                },
                "estimate_vs_actual": {
                    "tasks": measured.tasks,
                    "estimate_min": measured.estimate_min,
                    "actual_min": round1(measured.actual_min()),
                    "variance_min": round1(measured.actual_min() - measured.estimate_as_float()),
                },
                "plan_survival": {
                    "plan_accepted": counts.plan_accepted,
                    "blocks_moved": counts.blocks_moved,
                    "survival": optional_ratio(
                        counts.plan_accepted,
                        counts.plan_accepted + counts.blocks_moved,
                    ),
                },
                "interruptions": {
                    "held_arrived": counts.held_arrived,
                    "held_resolved": counts.held_resolved,
                    "defer": counts.defer,
                    "swap": counts.swap,
                    "dismiss": counts.dismiss,
                    "rate": optional_ratio(interruptions, counts.plan_accepted),
                },
                "follow_up": {
                    "tasks": latencies.len(),
                    "median_days": median(&latencies).map_or(Value::Null, |days| json!(round2(days))),
                },
            }),
            rows: 1,
            filters,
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
    limit: usize,
    offset: usize,
}

impl ListQuery {
    fn parse(object: &Map<String, Value>) -> Result<Self, ToolError> {
        let from = optional_date(object, "from")?;
        let to = optional_date(object, "to")?;
        if let (Some(from), Some(to)) = (from, to)
            && from > to
        {
            return Err(ToolError::new("from must not be after to"));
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
            limit: parse_limit(object)?,
            offset: parse_offset(object)?,
        })
    }

    fn matches(&self, task: &Task) -> bool {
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
            "limit": self.limit,
            "offset": self.offset,
        })
    }
}

/// Planned minutes for the blocks in one date range, grouped two ways.
#[derive(Debug, Default)]
struct PlannedTotals {
    total: u32,
    deep: u32,
    reactive: u32,
    admin: u32,
    by_project: BTreeMap<Option<String>, u32>,
}

impl PlannedTotals {
    fn add(&mut self, kind: Kind, project: Option<ProjectId>, minutes: u32) {
        self.total = self.total.saturating_add(minutes);
        match kind {
            Kind::Deep => self.deep = self.deep.saturating_add(minutes),
            Kind::Reactive => self.reactive = self.reactive.saturating_add(minutes),
            Kind::Admin => self.admin = self.admin.saturating_add(minutes),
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

/// Open, overdue, and waiting counts for one project.
#[derive(Debug, Clone, Copy, Default)]
struct HealthCounts {
    open: usize,
    overdue: usize,
    waiting: usize,
}

/// Waiting tasks for one person.
#[derive(Debug)]
struct PersonGroup {
    id: String,
    name: String,
    count: usize,
    due_count: usize,
    oldest_chase: Option<LocalDate>,
}

impl PersonGroup {
    const fn new(id: String, name: String) -> Self {
        Self {
            id,
            name,
            count: 0,
            due_count: 0,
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
    plan_accepted: u32,
    blocks_moved: u32,
    held_arrived: u32,
    held_resolved: u32,
    defer: u32,
    swap: u32,
    dismiss: u32,
}

impl DiagnosticCounts {
    const fn interruptions(&self) -> u32 {
        self.defer + self.swap
    }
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
            EventKind::PlanAccepted => counts.plan_accepted += 1,
            EventKind::BlockMoved => counts.blocks_moved += 1,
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
    let mut latencies = Vec::new();
    let mut counted: HashSet<TaskId> = HashSet::new();
    for task in tasks {
        let (Some(delegated), Some(completed)) = (task.delegated_at, task.completed_at) else {
            continue;
        };
        if !context.in_range(completed, from, to) {
            continue;
        }
        counted.insert(task.id);
        latencies.push(days_between(delegated, completed));
    }

    let mut delegated: HashMap<TaskId, Vec<Timestamp>> = HashMap::new();
    let mut completions: HashMap<TaskId, Vec<Timestamp>> = HashMap::new();
    for event in events {
        let Some(task) = event.task_id else {
            continue;
        };
        match event.kind {
            EventKind::Delegated => delegated.entry(task).or_default().push(event.at),
            EventKind::Completed => completions.entry(task).or_default().push(event.at),
            _ => {}
        }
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
            latencies.push(days_between(*delegated, *completed));
        }
    }
    latencies.sort_by(f64::total_cmp);
    latencies
}

/// Returns fractional days between two instants, never negative.
fn days_between(earlier: Timestamp, later: Timestamp) -> f64 {
    let seconds = (later - earlier).as_secs().max(0);
    f64::from(i32::try_from(seconds).unwrap_or(i32::MAX)) / 86_400.0
}

/// Returns the MCP tool definitions advertised by `tools/list`.
#[must_use]
pub fn definitions() -> Vec<Value> {
    vec![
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
            "Case-insensitive search over task titles only. Notes are never searched or returned.",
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
            "Planned minutes, completion counts, held resolutions, and carryover for a date range.",
            &range_schema(),
        ),
        tool_definition(
            "waiting_report",
            "Waiting-on ageing by person, with each waiting task and days waited.",
            &empty_schema(),
        ),
        tool_definition(
            "project_health",
            "Open, overdue, and waiting counts plus days since each project's latest block.",
            &empty_schema(),
        ),
        tool_definition(
            "completion_history",
            "Created, completed, and dropped counts for every local date in a range.",
            &range_schema(),
        ),
        tool_definition(
            "diagnostics",
            "Deep/reactive share, estimate versus actual, plan survival, interruptions, and follow-up latency.",
            &range_schema(),
        ),
    ]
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
            for key in ["project_id", "person_id"] {
                if let Some(text) = optional_str(object, key).ok().flatten()
                    && text.parse::<tally_core::ProjectId>().is_ok()
                {
                    filters.insert(key.to_owned(), json!(text));
                }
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

fn arguments_object(arguments: &Value) -> Result<&Map<String, Value>, ToolError> {
    arguments
        .as_object()
        .ok_or_else(|| ToolError::new("arguments must be a JSON object"))
}

fn field<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    object.get(key).filter(|value| !value.is_null())
}

fn optional_str<'a>(
    object: &'a Map<String, Value>,
    key: &str,
) -> Result<Option<&'a str>, ToolError> {
    match field(object, key) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.as_str())),
        Some(_) => Err(ToolError::new(format!("{key} must be a string"))),
    }
}

fn optional_u64(object: &Map<String, Value>, key: &str) -> Result<Option<u64>, ToolError> {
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

fn optional_date(object: &Map<String, Value>, key: &str) -> Result<Option<LocalDate>, ToolError> {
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

fn required_id<T>(object: &Map<String, Value>, key: &str) -> Result<T, ToolError>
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
    let from = optional_date(object, "from")?.ok_or_else(|| ToolError::new("from is required"))?;
    let to = optional_date(object, "to")?.ok_or_else(|| ToolError::new("to is required"))?;
    if from > to {
        return Err(ToolError::new("from must not be after to"));
    }
    Ok((from, to))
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

const fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Deep => "deep",
        Kind::Reactive => "reactive",
        Kind::Admin => "admin",
    }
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

fn planned_totals(
    blocks: &[Block],
    tasks: &[Task],
    from: LocalDate,
    to: LocalDate,
) -> PlannedTotals {
    let by_id: HashMap<BlockId, &Block> = blocks.iter().map(|block| (block.id, block)).collect();
    let mut totals = PlannedTotals::default();
    for task in tasks {
        let Some(block) = task.block_id.and_then(|id| by_id.get(&id)) else {
            continue;
        };
        if block.date < from || block.date > to {
            continue;
        }
        totals.add(task.kind, task.project_id, estimate_of(task));
    }
    totals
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

fn share(part: u32, total: u32) -> Option<f64> {
    ratio(part, total)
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

#[cfg(test)]
mod tests {
    use super::*;
    use tally_core::{BlockKind, Flexibility, Person, Project, Section, SectionId};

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
            event(EventKind::BlockMoved, at(d(2026, 12, 1), 15, 0), None, None),
        ];
        for event in &events {
            store.append(event).unwrap();
        }
    }

    fn invoke(store: &TaskStore, name: &str, arguments: impl Into<Value>) -> Value {
        let arguments = arguments.into();
        let service = ToolService::new(store, "unused-mcp-audit.log");
        service
            .invoke(name, &arguments, &context())
            .unwrap()
            .payload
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
    fn search_matches_titles_only_and_returns_a_small_shape() {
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

        let notes_only = invoke(&store, "search_tasks", json!({ "query": "secret" }));
        assert_eq!(notes_only["count"], 0, "notes must never be searched");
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
        assert_eq!(report["planned_minutes"]["total"], 120);
        assert_eq!(report["planned_minutes"]["by_kind"]["deep"], 90);
        assert_eq!(report["planned_minutes"]["by_kind"]["reactive"], 30);
        assert_eq!(report["planned_minutes"]["by_kind"]["admin"], 0);
        let by_project = report["planned_minutes"]["by_project"].as_array().unwrap();
        assert_eq!(by_project.len(), 2);
        assert_eq!(by_project[0]["project_id"], fixture.work.to_string());
        assert_eq!(by_project[0]["minutes"], 90);
        assert_eq!(report["counts"]["completed"], 2);
        assert_eq!(report["counts"]["dropped"], 1);
        assert_eq!(report["counts"]["snoozed"], 1);
        assert_eq!(report["counts"]["held_resolved"], 3);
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
        assert_eq!(people[0]["oldest_chase"], "2026-12-02");
        assert_eq!(people[1]["person_name"], "Sam");
        assert_eq!(people[1]["count"], 1);
        assert_eq!(people[1]["due_count"], 1);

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
        assert!(projects[0]["days_since_block"].is_null());
        assert_eq!(projects[1]["project_name"], "Work");
        assert_eq!(projects[1]["open"], 4);
        assert_eq!(projects[1]["overdue"], 2);
        assert_eq!(projects[1]["waiting"], 2);
        assert_eq!(projects[1]["days_since_block"], 2);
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
        assert_eq!(report["planned"]["total_min"], 120);
        assert_eq!(report["planned"]["deep_share"], 0.75);
        assert_eq!(report["planned"]["reactive_share"], 0.25);
        assert_eq!(report["estimate_vs_actual"]["tasks"], 2);
        assert_eq!(report["estimate_vs_actual"]["estimate_min"], 90);
        assert_eq!(report["estimate_vs_actual"]["actual_min"], 180.0);
        assert_eq!(report["estimate_vs_actual"]["variance_min"], 90.0);
        assert_eq!(report["plan_survival"]["plan_accepted"], 2);
        assert_eq!(report["plan_survival"]["blocks_moved"], 1);
        assert_eq!(report["plan_survival"]["survival"], 0.6667);
        assert_eq!(report["interruptions"]["held_arrived"], 1);
        assert_eq!(report["interruptions"]["held_resolved"], 3);
        assert_eq!(report["interruptions"]["defer"], 1);
        assert_eq!(report["interruptions"]["swap"], 1);
        assert_eq!(report["interruptions"]["dismiss"], 1);
        assert_eq!(report["interruptions"]["rate"], 1.0);
        assert_eq!(report["follow_up"]["tasks"], 1);
        assert_eq!(report["follow_up"]["median_days"], 2.02);

        let empty = invoke(
            &store,
            "diagnostics",
            json!({ "from": "2030-01-01", "to": "2030-01-02" }),
        );
        assert_eq!(empty["planned"]["total_min"], 0);
        assert_eq!(empty["planned"]["deep_share"], 0.0);
        assert!(empty["plan_survival"]["survival"].is_null());
        assert!(empty["interruptions"]["rate"].is_null());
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
        assert!(
            !service.call("search_tasks", &json!({ "query": "MIGRATION" }), &context)["isError"]
                .as_bool()
                .unwrap()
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

        let text = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3);
        for line in lines {
            let entry: Value = serde_json::from_str(line).unwrap();
            assert!(entry["at"].is_string());
            assert!(entry["tool"].is_string());
            assert!(entry["filters"].is_object());
            assert!(entry["rows"].is_u64());
        }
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
            (
                "list_tasks",
                json!({ "from": "2026-12-05", "to": "2026-12-01" }),
            ),
            ("get_task", json!({})),
            ("get_task", json!({ "id": "not-a-ulid" })),
            ("search_tasks", json!({})),
            ("search_tasks", json!({ "query": "   " })),
            ("search_tasks", json!({ "query": "x", "limit": 999 })),
            ("day_report", json!({ "from": "2026-12-01" })),
            (
                "day_report",
                json!({ "from": "2026-12-05", "to": "2026-12-01" }),
            ),
            (
                "completion_history",
                json!({ "from": "nope", "to": "2026-12-01" }),
            ),
            ("diagnostics", json!({ "from": "2026-12-01" })),
            ("waiting_report", json!([])),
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
}
