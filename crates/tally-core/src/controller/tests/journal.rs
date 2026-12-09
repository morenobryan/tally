//! The touched-row undo journal against the full-diff algorithm it replaced.
//!
//! Before each command the controller used to clone every task, block, and
//! held row and diff the whole state afterwards. It now journals only the rows
//! a command writes. These tests keep the old algorithm as an oracle and check
//! that both produce the same operations, in the same order, for sequences of
//! mixed commands, including refused and partially applied ones.

use super::*;
use crate::test_support::*;
use crate::wip;
use proptest::prelude::*;

/// A full copy of the state an undo entry covers: what the controller
/// cloned before and after every command until it journalled touched rows.
struct JournalSnapshot {
    tasks: HashMap<TaskId, Task>,
    blocks: Vec<Block>,
    held: Vec<HeldItem>,
    cap: WipCap,
    cap_persisted: bool,
}

/// The full-diff journal the controller used to compute, kept as the oracle
/// the touched-row journal must match operation for operation.
///
/// Every row is compared by full struct equality, so a restore carries the
/// exact timestamps and plan fields the command replaced. Tasks and blocks that
/// appeared get a delete on the undo side and a restore on redo; rows that
/// disappeared get the reverse. The store applies each list in phase order, so
/// listing a task before its block is harmless.
fn full_diff_ops(before: &JournalSnapshot, after: &JournalSnapshot) -> (Vec<UndoOp>, Vec<UndoOp>) {
    let mut undo_ops = Vec::new();
    let mut redo_ops = Vec::new();

    let mut task_ids: Vec<TaskId> = before
        .tasks
        .keys()
        .chain(after.tasks.keys())
        .copied()
        .collect();
    task_ids.sort_unstable();
    task_ids.dedup();
    for id in task_ids {
        match (before.tasks.get(&id), after.tasks.get(&id)) {
            (Some(old), Some(new)) if old != new => {
                undo_ops.push(UndoOp::RestoreTask(Box::new(old.clone())));
                redo_ops.push(UndoOp::RestoreTask(Box::new(new.clone())));
            }
            (Some(old), None) => {
                undo_ops.push(UndoOp::RestoreTask(Box::new(old.clone())));
                redo_ops.push(UndoOp::DeleteTask(id));
            }
            (None, Some(new)) => {
                undo_ops.push(UndoOp::DeleteTask(id));
                redo_ops.push(UndoOp::RestoreTask(Box::new(new.clone())));
            }
            _ => {}
        }
    }

    let before_blocks: HashMap<BlockId, &Block> = before
        .blocks
        .iter()
        .map(|block| (block.id, block))
        .collect();
    let after_blocks: HashMap<BlockId, &Block> =
        after.blocks.iter().map(|block| (block.id, block)).collect();
    let mut block_ids: Vec<BlockId> = before_blocks
        .keys()
        .chain(after_blocks.keys())
        .copied()
        .collect();
    block_ids.sort_unstable();
    block_ids.dedup();
    for id in block_ids {
        match (before_blocks.get(&id), after_blocks.get(&id)) {
            (Some(old), Some(new)) if old != new => {
                undo_ops.push(UndoOp::RestoreBlock((*old).clone()));
                redo_ops.push(UndoOp::RestoreBlock((*new).clone()));
            }
            (Some(old), None) => {
                undo_ops.push(UndoOp::RestoreBlock((*old).clone()));
                redo_ops.push(UndoOp::DeleteBlock(id));
            }
            (None, Some(new)) => {
                undo_ops.push(UndoOp::DeleteBlock(id));
                redo_ops.push(UndoOp::RestoreBlock((*new).clone()));
            }
            _ => {}
        }
    }

    let before_held: HashMap<HeldId, &HeldItem> =
        before.held.iter().map(|item| (item.id, item)).collect();
    let after_held: HashMap<HeldId, &HeldItem> =
        after.held.iter().map(|item| (item.id, item)).collect();
    let mut held_ids: Vec<HeldId> = before_held
        .keys()
        .chain(after_held.keys())
        .copied()
        .collect();
    held_ids.sort_unstable();
    held_ids.dedup();
    for id in held_ids {
        match (before_held.get(&id), after_held.get(&id)) {
            (Some(old), Some(new)) if old != new => {
                undo_ops.push(UndoOp::RestoreHeld((*old).clone()));
                redo_ops.push(UndoOp::RestoreHeld((*new).clone()));
            }
            (Some(old), None) => {
                undo_ops.push(UndoOp::RestoreHeld((*old).clone()));
                redo_ops.push(UndoOp::DeleteHeld(id));
            }
            (None, Some(new)) => {
                undo_ops.push(UndoOp::DeleteHeld(id));
                redo_ops.push(UndoOp::RestoreHeld((*new).clone()));
            }
            _ => {}
        }
    }

    if before.cap != after.cap || before.cap_persisted != after.cap_persisted {
        undo_ops.push(UndoOp::RestoreSetting {
            key: wip::settings_key().to_owned(),
            value: persisted_cap(before),
        });
        redo_ops.push(UndoOp::RestoreSetting {
            key: wip::settings_key().to_owned(),
            value: persisted_cap(after),
        });
    }

    (undo_ops, redo_ops)
}

/// Returns the setting value for `snapshot`, or [`None`] when it had no row.
fn persisted_cap(snapshot: &JournalSnapshot) -> Option<String> {
    snapshot
        .cap_persisted
        .then(|| snapshot.cap.get().to_string())
}

/// Copies the whole journalled state, as the old `journal_snapshot` did.
fn full_snapshot(c: &Controller<MemSink>) -> JournalSnapshot {
    let tasks = c
        .index
        .query(&all_tasks_query(c.now()))
        .into_iter()
        .map(|task| (task.id, task.clone()))
        .collect();
    JournalSnapshot {
        tasks,
        blocks: c.blocks.to_vec(),
        held: c.held.to_vec(),
        cap: c.cap,
        cap_persisted: c.cap_persisted,
    }
}

/// Runs `cmd` the way `dispatch` does and asserts the touched-row journal
/// equals the full diff of the state around it. Returns both sides.
fn dispatch_against_oracle(
    c: &mut Controller<MemSink>,
    cmd: Command,
) -> (Vec<UndoOp>, Vec<UndoOp>) {
    let label = format!("{cmd:?}");
    let before = full_snapshot(c);
    let mark = c.begin_journal();
    let now = c.now();
    let _ = c.dispatch_inner(cmd, now);
    let after = full_snapshot(c);
    let actual = c.finish_journal(mark);
    c.pending_journal = (Vec::new(), Vec::new());
    assert_eq!(actual, full_diff_ops(&before, &after), "{label}");
    actual
}

fn today() -> LocalDate {
    date(2026, 11, 25)
}

fn seeded() -> (Controller<MemSink>, SectionId) {
    let now = FixedClock::at(today()).now;
    let mut tasks = Vec::new();
    for n in 0..12_u16 {
        let mut task = Task::new(&format!("task {n}"), now).unwrap();
        match n % 4 {
            0 => {}
            1 => {
                task.state = State::Active;
                task.activated_at = Some(now);
                task.estimate_min = Some(15 + n * 5);
            }
            2 => {
                task.state = State::Active;
                task.activated_at = Some(now);
                task.started_at = Some(now);
            }
            _ => {
                task.state = State::Active;
                task.activated_at = Some(now);
                task.kind = Kind::Deep;
            }
        }
        tasks.push(task);
    }
    let make = |date, start, end, kind, flexibility| {
        Block::new(date, start, end, kind, flexibility, now).unwrap()
    };
    let blocks = vec![
        make(today(), 600, 720, BlockKind::Deep, Flexibility::Flexible),
        make(today(), 780, 840, BlockKind::Admin, Flexibility::Committed),
        make(
            today(),
            900,
            960,
            BlockKind::Reactive,
            Flexibility::Flexible,
        ),
        make(
            today().tomorrow().unwrap(),
            600,
            660,
            BlockKind::Admin,
            Flexibility::Flexible,
        ),
    ];
    let sink = MemSink::seeded(tasks.clone(), blocks.clone());
    let mut c = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks,
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks,
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: crate::calendar_events::CalendarPrefs::default(),
        },
        sink,
        Box::new(FixedClock::at(today())),
    );
    let Change::ProjectCreated(project) = c
        .dispatch(Command::CreateProject {
            name: "Site".into(),
        })
        .unwrap()
    else {
        unreachable!()
    };
    let Change::SectionCreated(section) = c
        .dispatch(Command::CreateSection {
            project,
            name: "Copy".into(),
        })
        .unwrap()
    else {
        unreachable!()
    };
    (c, section)
}

/// Builds one command from a generated `(choice, a, b)` triple, aimed at the
/// rows that exist now.
fn command(
    c: &Controller<MemSink>,
    section: SectionId,
    choice: u8,
    a: u8,
    b: u8,
) -> Option<Command> {
    let mut tasks: Vec<TaskId> = c.index.iter().map(|task| task.id).collect();
    tasks.sort_unstable();
    let mut blocks: Vec<BlockId> = c.blocks.iter().map(|block| block.id).collect();
    blocks.sort_unstable();
    let task = tasks.get(usize::from(a) % tasks.len().max(1)).copied();
    let block = blocks.get(usize::from(b) % blocks.len().max(1)).copied();
    let now = c.now();
    let start = 480 + u16::from(a % 24) * 30;
    let project = c
        .sections
        .iter()
        .find(|candidate| candidate.id == section)
        .map(|candidate| candidate.project_id);
    Some(match choice {
        0 => Command::Capture(format!("captured {a} !p{}", 1 + a % 4)),
        1 => Command::CaptureToday(format!("today {a}")),
        2 => Command::Complete(task?),
        3 => Command::Drop(task?),
        4 => Command::Start(task?),
        5 => Command::Accept(task?),
        6 => Command::Snooze {
            id: task?,
            until: ts(now.as_millisecond() + i64::from(b) * 3_600_000),
        },
        7 => Command::Wake(task?),
        8 => Command::SetPriority {
            id: task?,
            priority: [Priority::P1, Priority::P2, Priority::P3, Priority::P4][usize::from(b % 4)],
        },
        9 => Command::Hold(task?),
        10 => Command::ResolveHeld {
            id: c.held.first()?.id,
            action: [
                HeldResolution::Swap,
                HeldResolution::Defer,
                HeldResolution::Dismiss,
            ][usize::from(b % 3)],
        },
        11 => Command::AcceptPlan { date: today() },
        12 => Command::PlanInto {
            task: task?,
            block: block?,
        },
        13 => Command::UnplanTask(task?),
        14 => Command::CreateBlock {
            date: today(),
            start_min: start,
            end_min: start + 30 + u16::from(b % 4) * 15,
            kind: [BlockKind::Deep, BlockKind::Reactive, BlockKind::Admin][usize::from(b % 3)],
            flexibility: Flexibility::Flexible,
            project: project.filter(|_| b.is_multiple_of(2)),
            section: project.filter(|_| b.is_multiple_of(2)).map(|_| section),
        },
        15 => Command::MoveBlock {
            block: block?,
            start_min: start,
            end_min: start + 60,
        },
        16 => Command::DeleteBlock(block?),
        17 => Command::ReflowDay(today()),
        18 => Command::SetWipCap(1 + a % 10),
        19 => Command::AssignSection {
            id: task?,
            section: Some(section),
        },
        20 => Command::DeleteSection(section),
        21 => Command::SetDueOn {
            id: task?,
            due_on: today().checked_add(i64::from(b % 3).days()).ok(),
        },
        22 => Command::PlaceTask {
            task: task?,
            date: today(),
        },
        _ => Command::SetRecurrence {
            id: task?,
            rule: crate::recurrence::parse_rule("every day", today()),
            block: None,
        },
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn the_touched_row_journal_matches_the_full_diff(
        steps in prop::collection::vec((0_u8..26, any::<u8>(), any::<u8>()), 1..40)
    ) {
        let (mut c, section) = seeded();
        for (choice, a, b) in steps {
            match choice {
                24 => {
                    let _ = c.undo();
                }
                25 => {
                    let _ = c.redo();
                }
                _ => {
                    if let Some(cmd) = command(&c, section, choice, a, b) {
                        let _ = dispatch_against_oracle(&mut c, cmd);
                    }
                }
            }
        }
    }
}

#[test]
fn every_command_kind_matches_the_full_diff_in_a_fixed_sequence() {
    let (mut c, section) = seeded();
    let mut seen = std::collections::BTreeSet::new();
    for round in 0..3_u8 {
        for choice in 0..24_u8 {
            let a = round.wrapping_mul(37).wrapping_add(choice);
            let b = choice.wrapping_mul(11).wrapping_add(round);
            if let Some(cmd) = command(&c, section, choice, a, b) {
                let (undo_ops, redo_ops) = dispatch_against_oracle(&mut c, cmd);
                for op in undo_ops.iter().chain(&redo_ops) {
                    let name = format!("{op:?}");
                    let kind = name.split([' ', '(']).next().unwrap_or_default();
                    seen.insert(kind.to_owned());
                }
            }
        }
    }
    // A block on a free evening, created and deleted again.
    let evening = Command::CreateBlock {
        date: today(),
        start_min: 1260,
        end_min: 1320,
        kind: BlockKind::Admin,
        flexibility: Flexibility::Committed,
        project: None,
        section: None,
    };
    let (undo_ops, _) = dispatch_against_oracle(&mut c, evening);
    let [UndoOp::DeleteBlock(created)] = undo_ops.as_slice() else {
        panic!("creating a block journals one delete: {undo_ops:?}");
    };
    let (undo_ops, redo_ops) = dispatch_against_oracle(&mut c, Command::DeleteBlock(*created));
    for op in undo_ops.iter().chain(&redo_ops) {
        let name = format!("{op:?}");
        let kind = name.split([' ', '(']).next().unwrap_or_default();
        seen.insert(kind.to_owned());
    }
    seen.insert("DeleteBlock".to_owned());
    for kind in [
        "RestoreTask",
        "DeleteTask",
        "RestoreBlock",
        "DeleteBlock",
        "RestoreHeld",
        "DeleteHeld",
        "RestoreSetting",
    ] {
        assert!(
            seen.contains(kind),
            "the sequence exercises {kind}: {seen:?}"
        );
    }
}

#[test]
fn a_command_over_a_large_index_journals_only_the_task_it_writes() {
    let now = FixedClock::at(today()).now;
    let mut tasks: Vec<Task> = (0..5_000)
        .map(|n| Task::new(&format!("task {n}"), now).unwrap())
        .collect();
    for task in tasks.iter_mut().skip(1).step_by(2) {
        task.complete(now).unwrap();
    }
    let target = tasks[0].id;
    let mut c = controller_with(tasks.clone(), FixedClock::at(today()));
    *c.sink_mut() = MemSink::seeded(tasks, Vec::new());

    let mark = c.begin_journal();
    c.dispatch_inner(Command::Complete(target), now).unwrap();
    assert_eq!(
        c.index.journal_len(),
        1,
        "only the completed task is copied"
    );
    let (undo_ops, redo_ops) = c.finish_journal(mark);
    assert!(matches!(undo_ops.as_slice(), [UndoOp::RestoreTask(task)] if task.id == target));
    assert!(matches!(redo_ops.as_slice(), [UndoOp::RestoreTask(task)] if task.id == target));
}
