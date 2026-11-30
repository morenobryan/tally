//! The cold-start index budget: build a 50,000-task in-memory index.
//!
//! Run with `cargo bench -p tally-core index_build`. The tasks are generated
//! inside the bench with [`Task::new`], so no fixture data is committed. Task
//! construction happens in criterion's setup, outside the measured routine;
//! the reported figure is [`TaskIndex::new`] alone.

use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use tally_core::{Task, TaskIndex, Timestamp};

/// The personal-data ceiling the design budgets for.
const TASK_COUNT: usize = 50_000;

/// Builds the 50k tasks the design budget is sized for.
///
/// Every generated title is non-empty and far below the 500-grapheme limit,
/// so `Task::new` cannot reject one; `filter_map` keeps the bench free of a
/// lint-suppressed `unwrap`, and the assertion makes a shortfall loud instead
/// of quietly benchmarking fewer tasks.
fn tasks() -> Vec<Task> {
    let now = Timestamp::now();
    let tasks: Vec<Task> = (0..TASK_COUNT)
        .filter_map(|n| Task::new(&format!("benchmark task {n}"), now).ok())
        .collect();
    assert_eq!(tasks.len(), TASK_COUNT, "generated a short task set");
    tasks
}

fn index_build(c: &mut Criterion) {
    c.bench_function("index_build_50k", |b| {
        b.iter_batched(
            tasks,
            |tasks| TaskIndex::new(black_box(tasks)),
            BatchSize::LargeInput,
        );
    });
}

criterion_group!(benches, index_build);
criterion_main!(benches);
