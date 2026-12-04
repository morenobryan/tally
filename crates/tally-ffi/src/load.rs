//! Building a [`Controller`] from an open store, mirroring `tally-app`.
//!
//! [`build_controller`] follows `TallyApp::load` in
//! `crates/tally-app/src/app.rs` step for step: day templates, the undo
//! journal, tasks, projects, sections, persons, blocks, held items, the WIP
//! cap and entity metadata, then the same startup writes (rollover, today's
//! template, held-lane expiry). Keep the two in step when either changes, or
//! the spike measures a different startup than the app performs.
//!
//! The app's view-model refresh is not here: wave 2 builds that on top.

use std::time::Instant;

use jiff::civil::Weekday;
use tally_core::{
    Controller, ControllerSeed, SystemClock, TaskSink, TemplateBlock, UNDO_LIMIT, parse_stored_cap,
    settings_key,
};
use tally_store::{StoreError, TaskStore};

/// How long each startup phase took, in milliseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LoadPhases {
    /// Reading every row and building the controller's index.
    pub index_ms: u128,
    /// Startup writes: rollover, today's template, held-lane expiry.
    pub startup_writes_ms: u128,
}

/// A controller ready for commands, with what happened while building it.
#[derive(Debug)]
pub struct Loaded<S: TaskSink> {
    /// The controller, owning the store.
    pub controller: Controller<S>,
    /// Per-phase timings.
    pub phases: LoadPhases,
    /// Non-fatal startup problems, reported but not blocking (the app prints
    /// these to stderr).
    pub warnings: Vec<String>,
}

/// Reads everything the controller needs from `store` and builds it, then
/// runs the app's startup writes.
///
/// # Errors
///
/// Returns the first store read that fails. Startup write failures are
/// non-fatal, as in the app, and land in [`Loaded::warnings`].
pub fn build_controller(store: TaskStore) -> Result<Loaded<TaskStore>, StoreError> {
    // Seeds the default day template when the vault has none, then loads all
    // seven weekdays.
    let templates = store.day_templates()?;
    let undo_entries = store.undo_entries(UNDO_LIMIT)?;

    let index_started = Instant::now();
    let tasks = store.all()?;
    let projects = store.all_projects()?;
    let sections = store.all_sections()?;
    let persons = store.all_persons()?;
    let blocks = store.all_blocks()?;
    let held = store.held_items()?;
    let stored_cap = store.get_setting(settings_key())?;
    let cap_persisted = stored_cap.is_some();
    let cap = parse_stored_cap(stored_cap.as_deref());
    let folders = store.all_folders()?;
    let project_meta = store.project_meta()?;
    let section_icons = store.section_icons()?;
    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries,
            templates: templates.clone(),
            tasks,
            projects,
            sections,
            persons,
            blocks,
            held,
            cap,
            cap_persisted,
        },
        store,
        Box::new(SystemClock),
    );
    controller.load_entity_meta(folders, project_meta, section_icons);
    let index_ms = index_started.elapsed().as_millis();

    let writes_started = Instant::now();
    let warnings = startup_writes(&mut controller, &templates);
    let startup_writes_ms = writes_started.elapsed().as_millis();

    Ok(Loaded {
        controller,
        phases: LoadPhases {
            index_ms,
            startup_writes_ms,
        },
        warnings,
    })
}

/// The app's post-index startup writes, in the app's order.
fn startup_writes<S: TaskSink>(
    controller: &mut Controller<S>,
    templates: &[(Weekday, Vec<TemplateBlock>)],
) -> Vec<String> {
    let mut warnings = Vec::new();
    // Clear a plan stored for another date before today's blocks exist.
    let today = controller.today();
    if let Err(error) = controller.rollover(today) {
        warnings.push(format!("could not clear the previous day's plan: {error}"));
    }
    // Materialise today's template when the date has no blocks yet.
    if controller.blocks(today).is_empty() {
        let template = templates
            .iter()
            .find(|(day, _)| *day == today.weekday())
            .map_or(&[][..], |(_, rows)| rows.as_slice());
        if let Err(error) = controller.materialise_template(today, template) {
            warnings.push(format!("could not create today's template blocks: {error}"));
        }
    }
    // Expire held items now rather than on the first wake tick.
    if let Err(error) = controller.expire_held(controller.now()) {
        warnings.push(format!("could not expire the held lane: {error}"));
    }
    warnings
}
