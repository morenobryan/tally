# Recurring tasks: mutation testing results

Tool: `cargo-mutants` 27.1.0 with `--test-tool nextest`, run on 2026-12-08.
By default cargo-mutants runs only the tests of the package that owns the
mutated file, so a mutant counts as caught only when that crate's own tests
see it. Swift isn't covered. The Swift layer only draws, and the Rust code
these runs cover decides what it draws.

Legend: C = caught, M = missed, T = timeout, U = unviable (the mutant doesn't
compile).

## 1. Existing behaviour: `main` compared with the branch

**Scope.** The scope is every pre-existing function, on `main` (26de44dc), whose
span on the branch overlaps a line in `git diff main...HEAD`. That gives 98
functions. The brief's list adds `Task::complete`, `Task::drop_task`,
`TaskIndex::inbox_queue`, `meta_line` and `update_command`, which the branch
renamed to `update_commands`, for 104 functions in 20 files. Both sides ran
the same command, in a `git worktree` of `main` and on the branch:

```
cargo mutants --no-shuffle -j 3 --test-tool nextest \
  --file <each of the 20 files> --re '(replace (F1|F2|…) | in (F1|F2|…)$)'
```

**Totals**

| Run | Mutants | Caught | Missed | Timeout | Unviable |
|---|---|---|---|---|---|
| `main` | 456 | 341 | 48 | 0 | 67 |
| branch before this task's tests | 484 | 367 | 50 | 0 | 67 |
| branch after this task's tests | 483 | 375 | 41 | 0 | 67 |

**How mutants were paired.** Each mutant was matched to its counterpart on the
other side by file, function, mutation text and the exact source lines it
replaces. A second check compared, for each (file, function, mutation) group,
the number caught on each side.

**Result: no regression.** No mutant caught on `main` is missed or timed out on
the branch. The comparison raised two apparent differences:

- `replace && with || in Controller<S>::edit_task` is caught on `main` and
  shows as unviable on the branch. This is an artefact of the pairing by
  position. The branch adds one more `&&` to `edit_task`, which is caught, so
  the positions shift. Matched by source line, all six `&&` mutants that
  `main` catches are still caught on the branch. The unviable one is the
  `let`-chain `&&`, which doesn't compile when mutated to `||`, on both sides.
- `delete match arm Change::Captured(id) in apply_write` is caught on `main`
  and has no counterpart on the branch. The branch moved `create_task` out of
  `apply_write` into its own function. There, deleting the `Change::Captured`
  arm in the `dispatch_then` closure is caught (`writes.rs:142`), and the arm
  in the `find_map` can't be deleted without breaking the build (unviable).

The branch's 41 misses were all missed on `main` too. They are gaps in
existing pins that the branch didn't introduce, listed below. Seven of
`main`'s 48 misses are now caught. This task's tests catch six of them: the
three redacted `Debug` impls, both `tasks_with_next_wake` stubs, and
`snoozed_label`'s `>`. The branch's own `dispatch_group` tests catch the
seventh, `Controller<S>::dispatch_group -> Ok(vec![])`.

### Per-function table (C/M/T/U)

| File | Function | main C/M/T/U | branch C/M/T/U |
|---|---|---|---|
| tally-core/src/capture.rs | `<impl core::fmt::Debug for CaptureDraft>::fmt` | 0/1/0/0 | 1/0/0/0 |
| tally-core/src/capture.rs | `is_marker_token` | 4/0/0/0 | 6/0/0/0 |
| tally-core/src/capture.rs | `next_token_is_plain` | 5/0/0/0 | 5/0/0/0 |
| tally-core/src/capture.rs | `parse_capture_in` | 11/1/0/3 | 12/1/0/3 |
| tally-core/src/capture.rs | `parse_priority` | 5/1/0/0 | 5/1/0/0 |
| tally-core/src/capture.rs | `resolve_sections` | 5/0/0/0 | 5/0/0/0 |
| tally-core/src/controller.rs | `<impl fmt::Debug for Command>::fmt` | 0/1/0/0 | 1/0/0/0 |
| tally-core/src/controller.rs | `Command::undo_label` | 2/0/0/0 | 2/0/0/0 |
| tally-core/src/controller.rs | `Controller<S>::capture` | 2/0/0/1 | 2/0/0/1 |
| tally-core/src/controller.rs | `Controller<S>::dated` | — | 1/0/0/0 |
| tally-core/src/controller.rs | `Controller<S>::dispatch_group` | 0/1/0/1 | 1/0/0/1 |
| tally-core/src/controller.rs | `Controller<S>::dispatch_inner` | 2/1/0/1 | 2/1/0/1 |
| tally-core/src/controller.rs | `Controller<S>::edit_task` | 17/1/0/2 | 18/1/0/2 |
| tally-core/src/controller.rs | `Controller<S>::inbox_queue` | 1/0/0/1 | 1/0/0/1 |
| tally-core/src/controller.rs | `Controller<S>::materialise_template` | 2/0/0/0 | 2/0/0/0 |
| tally-core/src/controller.rs | `Controller<S>::materialise_template_with` | 5/0/0/0 | 6/0/0/0 |
| tally-core/src/controller.rs | `Controller<S>::planning_candidates` | 4/0/0/1 | 5/0/0/1 |
| tally-core/src/controller.rs | `Controller<S>::require_active_project` | 1/0/0/1 | 1/0/0/1 |
| tally-core/src/controller.rs | `Controller<S>::rollover` | 5/1/0/0 | 5/1/0/0 |
| tally-core/src/controller.rs | `Controller<S>::set_deadline_on` | 3/1/0/2 | 3/1/0/2 |
| tally-core/src/controller.rs | `Controller<S>::set_due_on` | 3/1/0/2 | 4/1/0/2 |
| tally-core/src/controller.rs | `Controller<S>::set_due_today` | 2/1/0/1 | 2/1/0/1 |
| tally-core/src/controller.rs | `Controller<S>::tasks` | 1/0/0/1 | 1/0/0/1 |
| tally-core/src/controller.rs | `Controller<S>::tasks_in_block` | 1/0/0/1 | 1/0/0/1 |
| tally-core/src/controller.rs | `Controller<S>::tasks_with_next_wake` | 0/2/0/2 | 2/0/0/2 |
| tally-core/src/controller.rs | `Controller<S>::transition` | 3/0/0/1 | 3/0/0/1 |
| tally-core/src/controller.rs | `Controller<S>::unscheduled_active` | 1/0/0/1 | 1/0/0/1 |
| tally-core/src/controller.rs | `all_tasks_query` | 0/0/0/1 | 0/0/0/1 |
| tally-core/src/index.rs | `TaskIndex::inbox_queue` | 2/0/0/1 | 2/0/0/1 |
| tally-core/src/index.rs | `TaskIndex::query` | 1/0/0/1 | 1/0/0/1 |
| tally-core/src/index.rs | `TaskIndex::query_with_next_wake` | 9/0/0/3 | 11/0/0/3 |
| tally-core/src/index.rs | `TaskIndex::search` | 1/0/0/1 | 3/0/0/1 |
| tally-core/src/index.rs | `TaskIndex::tasks_in_block` | 4/0/0/1 | 4/0/0/1 |
| tally-core/src/index.rs | `TaskIndex::unscheduled_active` | 2/0/0/1 | 3/0/0/1 |
| tally-core/src/index.rs | `compare` | 0/0/0/1 | 0/0/0/1 |
| tally-core/src/index.rs | `snooze_visible` | 3/0/0/0 | 3/0/0/0 |
| tally-core/src/query.rs | `<impl core::fmt::Debug for Query>::fmt` | 0/1/0/0 | 1/0/0/0 |
| tally-core/src/task.rs | `Task::complete` | 1/0/0/0 | 1/0/0/0 |
| tally-core/src/task.rs | `Task::drop_task` | 1/0/0/0 | 1/0/0/0 |
| tally-core/src/task.rs | `Task::is_chase_due` | 5/0/0/0 | 5/0/0/0 |
| tally-core/src/task.rs | `Task::is_terminal` | 2/0/0/0 | 2/0/0/0 |
| tally-ffi/src/screens/day.rs | `item` | 0/0/0/1 | 0/0/0/1 |
| tally-ffi/src/screens/details.rs | `TallySession::details_person_picker_refusal` | 3/0/0/0 | 3/0/0/0 |
| tally-ffi/src/screens/details.rs | `TallySession::details_save` | 0/0/0/1 | 0/0/0/1 |
| tally-ffi/src/screens/details.rs | `details_default_chase_date` | 2/0/0/0 | 2/0/0/0 |
| tally-ffi/src/screens/details.rs | `details_parse_title` | 1/0/0/1 | 1/0/0/1 |
| tally-ffi/src/screens/details.rs | `draft_of` | 1/0/0/1 | 1/0/0/1 |
| tally-ffi/src/screens/focus.rs | `task` | 0/0/0/1 | 0/0/0/1 |
| tally-ffi/src/screens/list.rs | `list_row` | 1/2/0/1 | 1/2/0/1 |
| tally-ffi/src/screens/waiting.rs | `waiting_snapshot` | 0/0/0/1 | 0/0/0/1 |
| tally-mcp/src/tools.rs | `ListQuery::matches` | 17/2/0/0 | 18/2/0/0 |
| tally-mcp/src/tools.rs | `ListQuery::parse` | 0/0/0/1 | 0/0/0/1 |
| tally-mcp/src/tools.rs | `ToolService<'a>::list_tasks` | 0/0/0/1 | 0/0/0/1 |
| tally-mcp/src/tools.rs | `definitions` | 2/0/0/0 | 2/0/0/0 |
| tally-mcp/src/tools.rs | `kind_name` | 2/0/0/0 | 2/0/0/0 |
| tally-mcp/src/tools.rs | `task_full` | 1/0/0/1 | 1/0/0/1 |
| tally-mcp/src/tools.rs | `task_summary` | 1/0/0/0 | 1/0/0/0 |
| tally-mcp/src/writes.rs | `apply_write` | 9/2/0/0 | 8/2/0/0 |
| tally-mcp/src/writes.rs | `update_commands` | 0/0/0/1 | 6/0/0/1 |
| tally-shell/src/screens/details.rs | `Shell::save_details` | 0/0/0/1 | 0/0/0/1 |
| tally-shell/src/screens/details.rs | `person_commands` | 1/0/0/1 | 1/0/0/1 |
| tally-shell/src/screens/list.rs | `Shell::list_act_on_task` | 2/0/0/0 | 2/0/0/0 |
| tally-shell/src/screens/list.rs | `Shell::list_handle_key` | 1/0/0/1 | 1/0/0/1 |
| tally-shell/src/screens/list.rs | `Shell::list_select` | 3/0/0/0 | 3/0/0/0 |
| tally-shell/src/screens/list.rs | `Shell::list_snooze` | 3/0/0/0 | 3/0/0/0 |
| tally-shell/src/shell.rs | `Shell::check_wakes` | 12/8/0/1 | 12/8/0/1 |
| tally-shell/src/shell.rs | `Shell::finish_completion` | 4/0/0/0 | 4/0/0/0 |
| tally-shell/src/shell.rs | `Shell::load_from` | 2/3/0/1 | 2/3/0/1 |
| tally-store/src/task_repo.rs | `RawTask::from_row` | 0/0/0/1 | 0/0/0/1 |
| tally-store/src/task_repo.rs | `decode_task` | 1/0/0/1 | 1/0/0/1 |
| tally-store/src/task_repo.rs | `rewrite_task` | 2/0/0/0 | 2/0/0/0 |
| tally-store/src/task_repo.rs | `write_task` | 1/0/0/0 | 1/0/0/0 |
| tally-viewmodel/src/details.rs | `DetailsDraft::command` | 3/0/0/1 | 3/0/0/1 |
| tally-viewmodel/src/details.rs | `DetailsDraft::from_task` | 0/0/0/1 | 0/0/0/1 |
| tally-viewmodel/src/details.rs | `DetailsDraft::id` | 0/0/0/1 | 0/0/0/1 |
| tally-viewmodel/src/details.rs | `DetailsDraft::is_unchanged` | 19/0/0/0 | 25/0/0/0 |
| tally-viewmodel/src/details.rs | `DetailsDraft::text` | 10/2/0/0 | 10/2/0/0 |
| tally-viewmodel/src/details.rs | `format_date` | 2/0/0/0 | 2/0/0/0 |
| tally-viewmodel/src/i18n.rs | `block_initial` | 2/0/0/0 | 2/0/0/0 |
| tally-viewmodel/src/i18n.rs | `chase_label` | 5/0/0/2 | 5/0/0/2 |
| tally-viewmodel/src/i18n/errors.rs | `localized_error_in` | 2/0/0/0 | 2/0/0/0 |
| tally-viewmodel/src/view_model.rs | `DayViewModel::refresh` | 9/2/0/0 | 9/2/0/0 |
| tally-viewmodel/src/view_model.rs | `TaskListRow::from_task` | 8/0/0/1 | 8/0/0/1 |
| tally-viewmodel/src/view_model.rs | `TaskListViewModel::complete_selected` | 2/1/0/1 | 2/1/0/1 |
| tally-viewmodel/src/view_model.rs | `TaskListViewModel::drop_selected` | 1/0/0/1 | 1/0/0/1 |
| tally-viewmodel/src/view_model.rs | `TaskListViewModel::error` | 3/0/0/0 | 3/0/0/0 |
| tally-viewmodel/src/view_model.rs | `TaskListViewModel::handle_sidebar` | 2/0/0/1 | 2/0/0/1 |
| tally-viewmodel/src/view_model.rs | `TaskListViewModel::order_tasks` | 8/0/0/0 | 8/0/0/0 |
| tally-viewmodel/src/view_model.rs | `TaskListViewModel::refresh` | 15/5/0/0 | 15/5/0/0 |
| tally-viewmodel/src/view_model.rs | `TaskListViewModel::refresh_summaries` | 1/1/0/0 | 1/1/0/0 |
| tally-viewmodel/src/view_model.rs | `TaskListViewModel::showing` | 1/0/0/0 | 1/0/0/0 |
| tally-viewmodel/src/view_model.rs | `TaskListViewModel::snooze_or_wake_selected` | 4/0/0/1 | 5/0/0/1 |
| tally-viewmodel/src/view_model.rs | `WaitingViewModel::refresh` | 4/1/0/2 | 4/1/0/2 |
| tally-viewmodel/src/view_model.rs | `block_label` | 2/0/0/0 | 2/0/0/0 |
| tally-viewmodel/src/view_model.rs | `capture_preview` | 8/0/0/0 | 8/0/0/0 |
| tally-viewmodel/src/view_model.rs | `focus_next` | 3/0/0/1 | 3/0/0/1 |
| tally-viewmodel/src/view_model.rs | `focus_sections` | 3/0/0/1 | 3/0/0/1 |
| tally-viewmodel/src/view_model.rs | `in_today` | 4/0/0/0 | 4/0/0/0 |
| tally-viewmodel/src/view_model.rs | `is_overdue` | 5/0/0/0 | 5/0/0/0 |
| tally-viewmodel/src/view_model.rs | `is_snoozed` | 5/0/0/0 | 6/0/0/0 |
| tally-viewmodel/src/view_model.rs | `is_started` | 4/0/0/0 | 4/0/0/0 |
| tally-viewmodel/src/view_model.rs | `item_from_proposal` | 0/0/0/1 | 0/0/0/1 |
| tally-viewmodel/src/view_model.rs | `item_from_task` | 0/0/0/1 | 0/0/0/1 |
| tally-viewmodel/src/view_model.rs | `meta_line` | 12/0/0/0 | 12/0/0/0 |
| tally-viewmodel/src/view_model.rs | `project_counts` | 0/2/0/0 | 0/2/0/0 |
| tally-viewmodel/src/view_model.rs | `snoozed_label` | 4/1/0/0 | 5/0/0/0 |
| tally-viewmodel/src/view_model.rs | `unplanned_rows` | 2/0/0/1 | 2/0/0/1 |
| tally-viewmodel/src/view_model.rs | `week_open_tasks` | 0/2/0/0 | 0/2/0/0 |


### Mutants missed on `main` and still missed on the branch (not regressions)

- `crates/tally-core/src/capture.rs:228:26: replace match guard !token.starts_with("~~") with true in parse_capture_in`
- `crates/tally-core/src/capture.rs:440:9: delete match arm "p4" in parse_priority`
- `crates/tally-core/src/controller.rs:1359:75: replace < with <= in Controller<S>::dispatch_inner`
- `crates/tally-core/src/controller.rs:2237:17: delete field include_snoozed from struct Query expression in Controller<S>::rollover`
- `crates/tally-core/src/controller.rs:3579:83: replace < with <= in Controller<S>::set_due_today`
- `crates/tally-core/src/controller.rs:3671:20: replace > with >= in Controller<S>::set_due_on`
- `crates/tally-core/src/controller.rs:3716:33: replace < with <= in Controller<S>::set_deadline_on`
- `crates/tally-core/src/controller.rs:3770:20: replace > with >= in Controller<S>::edit_task`
- `crates/tally-ffi/src/screens/list.rs:742:13: delete match arm "P2" in list_row`
- `crates/tally-ffi/src/screens/list.rs:743:13: delete match arm "P3" in list_row`
- `crates/tally-mcp/src/tools.rs:1040:58: replace > with >= in ListQuery::matches`
- `crates/tally-mcp/src/tools.rs:1069:32: replace || with && in ListQuery::matches`
- `crates/tally-mcp/src/writes.rs:68:17: delete match arm "drop_task" in apply_write`
- `crates/tally-mcp/src/writes.rs:70:17: delete match arm "start_task" in apply_write`
- `crates/tally-shell/src/shell.rs:323:13: delete field view_model from struct Self expression in Shell::load_from`
- `crates/tally-shell/src/shell.rs:326:13: delete field template_notice from struct Self expression in Shell::load_from`
- `crates/tally-shell/src/shell.rs:327:13: delete field trace from struct Self expression in Shell::load_from`
- `crates/tally-shell/src/shell.rs:980:75: replace || with && in Shell::check_wakes`
- `crates/tally-shell/src/shell.rs:981:55: replace && with || in Shell::check_wakes`
- `crates/tally-shell/src/shell.rs:981:37: replace == with != in Shell::check_wakes`
- `crates/tally-shell/src/shell.rs:985:26: replace || with && in Shell::check_wakes`
- `crates/tally-shell/src/shell.rs:987:26: replace == with != in Shell::check_wakes`
- `crates/tally-shell/src/shell.rs:990:42: replace && with || in Shell::check_wakes`
- `crates/tally-shell/src/shell.rs:990:45: delete ! in Shell::check_wakes`
- `crates/tally-shell/src/shell.rs:990:26: replace == with != in Shell::check_wakes`
- `crates/tally-viewmodel/src/details.rs:167:22: replace > with >= in DetailsDraft::text`
- `crates/tally-viewmodel/src/details.rs:179:26: replace > with >= in DetailsDraft::text`
- `crates/tally-viewmodel/src/view_model.rs:426:90: replace == with != in TaskListViewModel::refresh`
- `crates/tally-viewmodel/src/view_model.rs:448:43: replace && with || in TaskListViewModel::refresh`
- `crates/tally-viewmodel/src/view_model.rs:460:76: replace > with >= in TaskListViewModel::refresh`
- `crates/tally-viewmodel/src/view_model.rs:522:43: replace && with || in TaskListViewModel::refresh`
- `crates/tally-viewmodel/src/view_model.rs:522:76: delete ! in TaskListViewModel::refresh`
- `crates/tally-viewmodel/src/view_model.rs:605:13: delete field include_snoozed from struct Query expression in TaskListViewModel::refresh_summaries`
- `crates/tally-viewmodel/src/view_model.rs:1306:69: replace == with != in TaskListViewModel::complete_selected`
- `crates/tally-viewmodel/src/view_model.rs:2847:9: delete field states from struct Query expression in week_open_tasks`
- `crates/tally-viewmodel/src/view_model.rs:2848:9: delete field include_snoozed from struct Query expression in week_open_tasks`
- `crates/tally-viewmodel/src/view_model.rs:3351:9: delete field states from struct Query expression in project_counts`
- `crates/tally-viewmodel/src/view_model.rs:3352:9: delete field include_snoozed from struct Query expression in project_counts`
- `crates/tally-viewmodel/src/view_model.rs:3682:13: delete field include_snoozed from struct Query expression in WaitingViewModel::refresh`
- `crates/tally-viewmodel/src/view_model.rs:4497:45: replace == with != in DayViewModel::refresh`
- `crates/tally-viewmodel/src/view_model.rs:4524:60: replace == with != in DayViewModel::refresh`

## 2. New code: `--in-diff`

```
git diff main > branch.diff   # the committed branch plus this task's tests
cargo mutants --no-shuffle -j 3 --test-tool nextest --in-diff branch.diff
```

| Run | Mutants | Caught | Missed | Timeout | Unviable |
|---|---|---|---|---|---|
| first run (HEAD f3af84a4) | 423 | 327 | 27 | 0 | 69 |
| final run (with new tests and exclusions) | 420 | 351 | **0** | **0** | 69 |

The final run has 3 fewer mutants because `.cargo/mutants.toml` excludes the
three equivalent mutants.

### First-run survivors and how each was handled

| Mutant | Handling |
|---|---|
| `capture.rs` `<impl Debug for CaptureDraft>::fmt -> Ok(Default)` | Killed. The test `draft_debug_names_the_rule_but_not_the_title` checks that the redacted view shows the rule and hides the title. |
| `capture.rs:250` match guard `is_marker_token(token)` → `true` | **Equivalent**, excluded (see below). |
| `capture.rs` `is_emphasis` `len() > 1` → `>=` | Killed. `a_bare_star_is_a_rejected_sigil_not_emphasis` checks that a lone `*` is rejected and isn't treated as emphasis. |
| `controller.rs` `<impl Debug for Command>::fmt -> Ok(Default)` | Killed. `set_recurrence_debug_shows_the_rule`. |
| `controller.rs` `tasks_with_next_wake` → `(vec![], None)` / `(vec![], Some(_))` | Killed. `tasks_with_next_wake_returns_the_tasks_and_the_next_wake`. (Also missed on `main`.) |
| `controller.rs:2298` `plan_recurring` `due < date` → `<=` | **Equivalent**, excluded. |
| `controller.rs` `set_recurrence` `due > deadline` → `>=` | Killed. `snapping_onto_the_deadline_itself_is_allowed`. |
| `controller.rs` `spawn_next_copy` `!blocks.is_empty() && …` → `\|\|` | Killed. `completing_before_the_next_day_exists_leaves_the_copy_for_that_day` checks that the copy isn't marked as offered, and that opening the day later plans it. Under the mutant, the copy is marked as offered a day that has no blocks, and is then never planned. |
| `query.rs` `<impl Debug for Query>::fmt -> Ok(Default)` | Killed. `query_debug_shows_its_filters`. |
| `recurrence.rs` `WeekdaySet::from_days` `\|` → `^` | Killed. `a_repeated_weekday_is_named_once` (`every mon monday`, and duplicates in `from_days`). |
| `recurrence.rs:342` `first_on_or_after` `interval * 7 + 7` → `* 7` | **Equivalent**, excluded. |
| ffi `details.rs` `kind_of` → `Some(Default)`, arms `"deep"` and `"reactive"` deleted | Killed. `block_kind_codes_round_trip`. |
| ffi `details.rs` `details_block_choices` `flexible`: `start_min ==` → `!=`, `kind ==` → `!=` | Killed. `details_block_choices_flag_only_their_own_committed_pair`: a committed 14:00 Admin entry and a committed 09:00 Deep entry must not make the flexible 09:00 Admin pair rigid. |
| mcp `writes.rs` `repeat_block` arm `Some("reactive")` deleted | Killed. `update_task_changes_only_the_repeat_block`. |
| mcp `writes.rs` `update_commands` `rule.is_none() && block.is_some()` → `\|\|` | Killed. `update_task_null_repeat_block_on_a_plain_task_is_a_plain_edit`. |
| mcp `writes.rs` `update_commands` `block == …` → `!=` | Killed. `update_task_changes_only_the_repeat_block`: with the rule unchanged, a block-only change must reach `SetRecurrence`. |
| store `task_repo.rs` `decode_pref_block` `&&` → `\|\|`, `< 1440` → `<=` | Killed. `pref_block_columns_decode_together_and_in_range`. |
| viewmodel `details.rs` `repeat_preview_in` match guard `same == rule` → `true` | Killed. `a_changed_rule_does_not_keep_the_old_anchor`. |
| viewmodel `details.rs` `block_choices` `entry.start_min == pair.start_min` → `!=` | Killed. `block_choices_judge_each_start_on_its_own`. |
| viewmodel `view_model.rs` `preferred_block_reason` `\|\|` → `&&` and `due > day` → `<` | Killed. `preferred_block_reason_only_speaks_for_unplanned_copies_due_by_the_day` covers overdue, due today, not yet due, and already planned. |
| viewmodel `view_model.rs` `snoozed_label` `until > now` → `>=` | Killed. `a_snooze_ending_now_is_not_labelled_snoozed`. (Also missed on `main`.) |

### Equivalent mutants (excluded in `.cargo/mutants.toml`)

1. `capture.rs:250:26` replaces the match guard `is_marker_token(token)` with
   `true` in `parse_capture_in`. With the mutant, a `*x*` or `**x` emphasis
   token is pushed as a rule candidate, but it can never resolve. After the
   sigil is stripped, the candidate text still contains a `*`. No word in the
   rule grammar contains `*`, so `parse_rule` fails, and the token stays in
   the title unconsumed and unrejected, exactly as before.
2. `controller.rs:2298:38` replaces `<` with `<=` in
   `Controller<S>::plan_recurring`. In `due == date || (due < date && date == today)`,
   the only case the mutant adds is `due == date`, which the first disjunct
   already accepts.
3. `recurrence.rs:342:35` replaces `+` with `*` in
   `Recurrence::first_on_or_after`. The weekly scan window
   `0..=interval*7+7` already holds the first hit, which is at most
   `interval*7+6` days away. Any longer window, such as `interval*49`, finds
   the same first date. With an empty weekday set there is no hit in either
   window, and both fall back to `start`.

The exclusion patterns include `file:line:col`, so if the code moves they stop
matching. The mutant then shows up again instead of silently covering a
different one.

### Final in-diff per-function table

The last column is the number missed in the first run.

| File | Function | kind | caught | missed | timeout | unviable | first-run missed |
|---|---|---|---|---|---|---|---|
| tally-core/src/capture.rs | `<impl core::fmt::Debug for CaptureDraft>::fmt` | pre-existing | 1 | 0 | 0 | 0 | 1 |
| tally-core/src/capture.rs | `is_emphasis` | new | 8 | 0 | 0 | 0 | 1 |
| tally-core/src/capture.rs | `is_marker_token` | pre-existing | 4 | 0 | 0 | 0 | 0 |
| tally-core/src/capture.rs | `parse_capture_in` | pre-existing | 1 | 0 | 0 | 1 | 1 |
| tally-core/src/capture.rs | `resolve_rules` | new | 1 | 0 | 0 | 1 | 0 |
| tally-core/src/controller.rs | `<impl fmt::Debug for Command>::fmt` | pre-existing | 1 | 0 | 0 | 0 | 1 |
| tally-core/src/controller.rs | `Command::undo_label` | pre-existing | 2 | 0 | 0 | 0 | 0 |
| tally-core/src/controller.rs | `Controller<S>::capture` | pre-existing | 0 | 0 | 0 | 1 | 0 |
| tally-core/src/controller.rs | `Controller<S>::check_preferred_block` | new | 8 | 0 | 0 | 0 | 0 |
| tally-core/src/controller.rs | `Controller<S>::continue_series` | new | 3 | 0 | 0 | 0 | 0 |
| tally-core/src/controller.rs | `Controller<S>::dated` | new | 1 | 0 | 0 | 1 | 0 |
| tally-core/src/controller.rs | `Controller<S>::dispatch_inner` | pre-existing | 0 | 0 | 0 | 1 | 0 |
| tally-core/src/controller.rs | `Controller<S>::dispatch_then` | new | 1 | 0 | 0 | 1 | 0 |
| tally-core/src/controller.rs | `Controller<S>::edit_task` | pre-existing | 1 | 0 | 0 | 1 | 0 |
| tally-core/src/controller.rs | `Controller<S>::materialise_template_with` | pre-existing | 3 | 0 | 0 | 0 | 0 |
| tally-core/src/controller.rs | `Controller<S>::offer_preferred_block` | new | 7 | 0 | 0 | 0 | 0 |
| tally-core/src/controller.rs | `Controller<S>::offers_preferred_block` | new | 9 | 0 | 0 | 0 | 0 |
| tally-core/src/controller.rs | `Controller<S>::plan_recurring` | new | 11 | 0 | 0 | 0 | 1 |
| tally-core/src/controller.rs | `Controller<S>::planning_candidates` | pre-existing | 2 | 0 | 0 | 1 | 0 |
| tally-core/src/controller.rs | `Controller<S>::set_deadline_on` | pre-existing | 0 | 0 | 0 | 1 | 0 |
| tally-core/src/controller.rs | `Controller<S>::set_due_on` | pre-existing | 1 | 0 | 0 | 1 | 0 |
| tally-core/src/controller.rs | `Controller<S>::set_due_today` | pre-existing | 0 | 0 | 0 | 1 | 0 |
| tally-core/src/controller.rs | `Controller<S>::set_recurrence` | new | 4 | 0 | 0 | 2 | 1 |
| tally-core/src/controller.rs | `Controller<S>::spawn_next_copy` | new | 7 | 0 | 0 | 2 | 1 |
| tally-core/src/controller.rs | `Controller<S>::tasks` | pre-existing | 1 | 0 | 0 | 1 | 0 |
| tally-core/src/controller.rs | `Controller<S>::tasks_with_next_wake` | pre-existing | 2 | 0 | 0 | 2 | 2 |
| tally-core/src/controller.rs | `Controller<S>::unscheduled_active` | pre-existing | 1 | 0 | 0 | 1 | 0 |
| tally-core/src/controller.rs | `all_tasks_query` | pre-existing | 0 | 0 | 0 | 1 | 0 |
| tally-core/src/controller.rs | `apply_rule` | new | 3 | 0 | 0 | 0 | 0 |
| tally-core/src/controller.rs | `recurred` | new | 0 | 0 | 0 | 1 | 0 |
| tally-core/src/index.rs | `TaskIndex::query_with_next_wake` | pre-existing | 4 | 0 | 0 | 2 | 0 |
| tally-core/src/index.rs | `TaskIndex::search` | pre-existing | 3 | 0 | 0 | 1 | 0 |
| tally-core/src/index.rs | `TaskIndex::unscheduled_active` | pre-existing | 2 | 0 | 0 | 1 | 0 |
| tally-core/src/index.rs | `upcoming` | new | 2 | 0 | 0 | 0 | 0 |
| tally-core/src/query.rs | `<impl core::fmt::Debug for Query>::fmt` | pre-existing | 1 | 0 | 0 | 0 | 1 |
| tally-core/src/recurrence.rs | `Recurrence::english_label` | new | 2 | 0 | 0 | 0 | 0 |
| tally-core/src/recurrence.rs | `Recurrence::first_on_or_after` | new | 18 | 0 | 0 | 0 | 1 |
| tally-core/src/recurrence.rs | `Recurrence::from_canonical` | new | 6 | 0 | 0 | 1 | 0 |
| tally-core/src/recurrence.rs | `Recurrence::next_after` | new | 1 | 0 | 0 | 0 | 0 |
| tally-core/src/recurrence.rs | `Recurrence::snap` | new | 1 | 0 | 0 | 0 | 0 |
| tally-core/src/recurrence.rs | `Recurrence::to_canonical` | new | 2 | 0 | 0 | 0 | 0 |
| tally-core/src/recurrence.rs | `WeekdaySet::contains` | new | 5 | 0 | 0 | 0 | 0 |
| tally-core/src/recurrence.rs | `WeekdaySet::from_days` | new | 3 | 0 | 0 | 0 | 1 |
| tally-core/src/recurrence.rs | `WeekdaySet::is_empty` | new | 4 | 0 | 0 | 0 | 0 |
| tally-core/src/recurrence.rs | `WeekdaySet::iter` | new | 1 | 0 | 0 | 1 | 0 |
| tally-core/src/recurrence.rs | `bit` | new | 3 | 0 | 0 | 0 | 0 |
| tally-core/src/recurrence.rs | `days_between` | new | 3 | 0 | 0 | 2 | 0 |
| tally-core/src/recurrence.rs | `english_ordinal` | new | 10 | 0 | 0 | 0 | 0 |
| tally-core/src/recurrence.rs | `monthly_on_or_after` | new | 2 | 0 | 0 | 0 | 0 |
| tally-core/src/recurrence.rs | `monthly_tail` | new | 3 | 0 | 0 | 1 | 0 |
| tally-core/src/recurrence.rs | `ordinal` | new | 3 | 0 | 0 | 0 | 0 |
| tally-core/src/recurrence.rs | `parse_rule` | new | 8 | 0 | 0 | 1 | 0 |
| tally-core/src/recurrence.rs | `weekday_code` | new | 2 | 0 | 0 | 0 | 0 |
| tally-core/src/recurrence.rs | `weekday_name` | new | 1 | 0 | 0 | 1 | 0 |
| tally-core/src/recurrence.rs | `weekday_on_or_after` | new | 1 | 0 | 0 | 0 | 0 |
| tally-core/src/recurrence.rs | `weekday_short_en` | new | 2 | 0 | 0 | 0 | 0 |
| tally-core/src/recurrence.rs | `weekdays` | new | 3 | 0 | 0 | 0 | 0 |
| tally-core/src/task.rs | `Task::is_upcoming` | new | 8 | 0 | 0 | 0 | 0 |
| tally-ffi/src/screens/day.rs | `item` | pre-existing | 0 | 0 | 0 | 1 | 0 |
| tally-ffi/src/screens/details.rs | `TallySession::details_block_choices` | new | 7 | 0 | 0 | 1 | 2 |
| tally-ffi/src/screens/details.rs | `TallySession::details_repeat_preview` | new | 0 | 0 | 0 | 1 | 0 |
| tally-ffi/src/screens/details.rs | `details_repeat_labels` | new | 0 | 0 | 0 | 1 | 0 |
| tally-ffi/src/screens/details.rs | `draft_of` | pre-existing | 1 | 0 | 0 | 1 | 0 |
| tally-ffi/src/screens/details.rs | `kind_code` | new | 2 | 0 | 0 | 0 | 0 |
| tally-ffi/src/screens/details.rs | `kind_of` | new | 5 | 0 | 0 | 0 | 3 |
| tally-ffi/src/screens/focus.rs | `task` | pre-existing | 0 | 0 | 0 | 1 | 0 |
| tally-ffi/src/screens/list.rs | `list_row` | pre-existing | 0 | 0 | 0 | 1 | 0 |
| tally-ffi/src/screens/waiting.rs | `waiting_snapshot` | pre-existing | 0 | 0 | 0 | 1 | 0 |
| tally-mcp/src/tools.rs | `ListQuery::matches` | pre-existing | 5 | 0 | 0 | 0 | 0 |
| tally-mcp/src/tools.rs | `ToolService<'a>::list_tasks` | pre-existing | 0 | 0 | 0 | 1 | 0 |
| tally-mcp/src/tools.rs | `definitions` | pre-existing | 2 | 0 | 0 | 0 | 0 |
| tally-mcp/src/tools.rs | `recurrence_json` | new | 1 | 0 | 0 | 0 | 0 |
| tally-mcp/src/tools.rs | `repeat_block_schema` | new | 1 | 0 | 0 | 0 | 0 |
| tally-mcp/src/tools.rs | `task_full` | pre-existing | 1 | 0 | 0 | 0 | 0 |
| tally-mcp/src/tools.rs | `task_summary` | pre-existing | 1 | 0 | 0 | 0 | 0 |
| tally-mcp/src/writes.rs | `apply_write` | pre-existing | 4 | 0 | 0 | 0 | 0 |
| tally-mcp/src/writes.rs | `create_task` | new | 3 | 0 | 0 | 1 | 0 |
| tally-mcp/src/writes.rs | `dispatch_all` | new | 2 | 0 | 0 | 0 | 0 |
| tally-mcp/src/writes.rs | `parse_repeat` | new | 0 | 0 | 0 | 1 | 0 |
| tally-mcp/src/writes.rs | `repeat_block` | new | 4 | 0 | 0 | 1 | 1 |
| tally-mcp/src/writes.rs | `update_commands` | pre-existing | 6 | 0 | 0 | 1 | 2 |
| tally-shell/src/screens/details.rs | `Shell::save_details` | pre-existing | 0 | 0 | 0 | 1 | 0 |
| tally-shell/src/screens/details.rs | `person_commands` | pre-existing | 1 | 0 | 0 | 1 | 0 |
| tally-shell/src/screens/list.rs | `Shell::list_act_on_task` | pre-existing | 2 | 0 | 0 | 0 | 0 |
| tally-shell/src/screens/list.rs | `Shell::list_handle_key` | pre-existing | 1 | 0 | 0 | 1 | 0 |
| tally-shell/src/shell.rs | `Shell::check_wakes` | pre-existing | 0 | 0 | 0 | 1 | 0 |
| tally-shell/src/shell.rs | `Shell::finish_completion` | pre-existing | 3 | 0 | 0 | 0 | 0 |
| tally-shell/src/shell.rs | `Shell::load_from` | pre-existing | 0 | 0 | 0 | 1 | 0 |
| tally-store/src/task_repo.rs | `RawTask::from_row` | pre-existing | 0 | 0 | 0 | 1 | 0 |
| tally-store/src/task_repo.rs | `block_kind_str` | new | 2 | 0 | 0 | 0 | 0 |
| tally-store/src/task_repo.rs | `decode_pref_block` | new | 8 | 0 | 0 | 1 | 2 |
| tally-store/src/task_repo.rs | `decode_task` | pre-existing | 0 | 0 | 0 | 1 | 0 |
| tally-store/src/task_repo.rs | `rewrite_task` | pre-existing | 1 | 0 | 0 | 0 | 0 |
| tally-store/src/task_repo.rs | `write_task` | pre-existing | 1 | 0 | 0 | 0 | 0 |
| tally-viewmodel/src/details.rs | `DetailsDraft::commands` | new | 4 | 0 | 0 | 1 | 0 |
| tally-viewmodel/src/details.rs | `DetailsDraft::from_task` | pre-existing | 0 | 0 | 0 | 1 | 0 |
| tally-viewmodel/src/details.rs | `DetailsDraft::is_unchanged` | pre-existing | 8 | 0 | 0 | 0 | 0 |
| tally-viewmodel/src/details.rs | `DetailsDraft::rule` | new | 3 | 0 | 0 | 1 | 0 |
| tally-viewmodel/src/details.rs | `anchored_dates` | new | 1 | 0 | 0 | 0 | 0 |
| tally-viewmodel/src/details.rs | `block_choices` | new | 9 | 0 | 0 | 1 | 1 |
| tally-viewmodel/src/details.rs | `capitalized` | new | 2 | 0 | 0 | 0 | 0 |
| tally-viewmodel/src/details.rs | `format_rule` | new | 2 | 0 | 0 | 0 | 0 |
| tally-viewmodel/src/details.rs | `parse_repeat` | new | 0 | 0 | 0 | 1 | 0 |
| tally-viewmodel/src/details.rs | `parse_repeat_in` | new | 0 | 0 | 0 | 1 | 0 |
| tally-viewmodel/src/details.rs | `repeat_dates` | new | 1 | 0 | 0 | 0 | 0 |
| tally-viewmodel/src/details.rs | `repeat_preview` | new | 3 | 0 | 0 | 0 | 0 |
| tally-viewmodel/src/details.rs | `repeat_preview_in` | new | 8 | 0 | 0 | 0 | 1 |
| tally-viewmodel/src/i18n.rs | `pref_block_label` | new | 2 | 0 | 0 | 0 | 0 |
| tally-viewmodel/src/i18n.rs | `rule_label` | new | 3 | 0 | 0 | 0 | 0 |
| tally-viewmodel/src/i18n.rs | `weekday_list` | new | 5 | 0 | 0 | 0 | 0 |
| tally-viewmodel/src/i18n/errors.rs | `localized_error_in` | pre-existing | 2 | 0 | 0 | 0 | 0 |
| tally-viewmodel/src/view_model.rs | `DayViewModel::refresh` | pre-existing | 1 | 0 | 0 | 0 | 0 |
| tally-viewmodel/src/view_model.rs | `TaskListRow::from_task` | pre-existing | 0 | 0 | 0 | 1 | 0 |
| tally-viewmodel/src/view_model.rs | `TaskListViewModel::complete_selected` | pre-existing | 1 | 0 | 0 | 1 | 0 |
| tally-viewmodel/src/view_model.rs | `TaskListViewModel::drop_selected` | pre-existing | 1 | 0 | 0 | 1 | 0 |
| tally-viewmodel/src/view_model.rs | `TaskListViewModel::order_tasks` | pre-existing | 1 | 0 | 0 | 0 | 0 |
| tally-viewmodel/src/view_model.rs | `TaskListViewModel::refresh` | pre-existing | 1 | 0 | 0 | 0 | 0 |
| tally-viewmodel/src/view_model.rs | `TaskListViewModel::snooze_or_wake_selected` | pre-existing | 3 | 0 | 0 | 1 | 0 |
| tally-viewmodel/src/view_model.rs | `TaskListViewModel::take_notice` | new | 2 | 0 | 0 | 1 | 0 |
| tally-viewmodel/src/view_model.rs | `WaitingViewModel::refresh` | pre-existing | 1 | 0 | 0 | 0 | 0 |
| tally-viewmodel/src/view_model.rs | `capture_preview` | pre-existing | 2 | 0 | 0 | 0 | 0 |
| tally-viewmodel/src/view_model.rs | `focus_next` | pre-existing | 1 | 0 | 0 | 1 | 0 |
| tally-viewmodel/src/view_model.rs | `focus_sections` | pre-existing | 1 | 0 | 0 | 1 | 0 |
| tally-viewmodel/src/view_model.rs | `is_snoozed` | pre-existing | 6 | 0 | 0 | 0 | 0 |
| tally-viewmodel/src/view_model.rs | `item_from_proposal` | pre-existing | 0 | 0 | 0 | 1 | 0 |
| tally-viewmodel/src/view_model.rs | `item_from_task` | pre-existing | 0 | 0 | 0 | 1 | 0 |
| tally-viewmodel/src/view_model.rs | `preferred_block_reason` | new | 13 | 0 | 0 | 0 | 2 |
| tally-viewmodel/src/view_model.rs | `recurred_notice` | new | 3 | 0 | 0 | 0 | 0 |
| tally-viewmodel/src/view_model.rs | `repeat_label` | new | 2 | 0 | 0 | 0 | 0 |
| tally-viewmodel/src/view_model.rs | `snoozed_label` | pre-existing | 5 | 0 | 0 | 0 | 1 |
| tally-viewmodel/src/view_model.rs | `unplanned_rows` | pre-existing | 1 | 0 | 0 | 1 | 0 |
| tally-viewmodel/src/view_model.rs | `upcoming_label` | new | 2 | 0 | 0 | 0 | 0 |

## Bugs found

None. Every survivor was either a missing assertion or an equivalent mutant.
No production code changed.
