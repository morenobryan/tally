//! Tests for the list exports, driven through [`TallySession`] over seeded
//! temporary dev vaults by a client that mirrors the Swift adapter.

use tally_core::DomainError;
use tally_viewmodel::i18n::localized_error;

use super::*;
use crate::screens::shell::{BridgeAppMode, BridgeNoticeKind};
use crate::session::tests::open_seeded;

/// Mirrors the Swift list adapter: keeps the row revision and the row table,
/// and resolves every snapshot to its full rows.
struct Client {
    _temp: tempfile::TempDir,
    session: TallySession,
    revision: u64,
    table: Vec<ListRow>,
    rows: Vec<ListRow>,
}

/// One resolved snapshot.
struct View {
    snap: ListSnapshot,
    rows: Vec<ListRow>,
    /// Whether the call sent any rows (`order` at least).
    sent: bool,
    /// How many rows crossed with their text.
    added: usize,
}

impl View {
    fn selected(&self) -> Option<&str> {
        self.snap.selected_id.as_deref()
    }

    fn count_of(&self, id: &str) -> u32 {
        self.snap
            .sidebar
            .iter()
            .find(|item| item.id == id)
            .unwrap()
            .count
    }

    fn sidebar_id(&self, label: &str) -> String {
        self.snap
            .sidebar
            .iter()
            .find(|item| item.label == label)
            .unwrap()
            .id
            .clone()
    }
}

impl Client {
    fn new(count: u32) -> Self {
        let (temp, session) = open_seeded(count);
        Self {
            _temp: temp,
            session,
            revision: 0,
            table: Vec::new(),
            rows: Vec::new(),
        }
    }

    fn apply(&mut self, snap: ListSnapshot) -> View {
        let mut sent = false;
        let mut added = 0;
        if let Some(rows) = &snap.rows {
            sent = true;
            added = rows.added.len();
            if rows.reset {
                self.table.clear();
            }
            for entry in &rows.added {
                let slot = entry.slot as usize;
                assert!(slot <= self.table.len(), "new slots arrive in order");
                if slot == self.table.len() {
                    self.table.push(entry.row.clone());
                } else {
                    self.table[slot] = entry.row.clone();
                }
            }
            self.rows = rows
                .order
                .iter()
                .map(|slot| self.table[*slot as usize].clone())
                .collect();
            self.revision = snap.rows_revision;
        }
        View {
            snap,
            rows: self.rows.clone(),
            sent,
            added,
        }
    }

    /// A snapshot as a newly created adapter would ask for it.
    fn fresh(&mut self) -> View {
        let snap = self.session.list_snapshot(0);
        self.apply(snap)
    }

    fn snapshot(&mut self) -> View {
        let snap = self.session.list_snapshot(self.revision);
        self.apply(snap)
    }

    /// `TaskListView::apply` with the list owning the keyboard: the key,
    /// then a snooze when the key asks for one.
    fn send(&mut self, key: ListKey) -> View {
        if let Some(ListAction::Snooze { id }) = self.session.list_handle_key(key, false) {
            self.session.list_snooze(id);
        }
        self.snapshot()
    }

    fn select(&mut self, id: &str) -> View {
        self.session.list_select(id.to_owned());
        self.snapshot()
    }

    fn choose(&mut self, id: &str) -> View {
        self.session.list_choose_sidebar(id.to_owned());
        self.snapshot()
    }

    fn query(&mut self, query: &str) -> View {
        self.session.list_set_query(query.to_owned());
        self.snapshot()
    }

    /// The composer: files into the viewed project, as the Swift model does.
    fn capture(&mut self, text: &str) -> View {
        let project = match self.session.list_snapshot(self.revision).filter {
            ListFilter::Project { id } => Some(id),
            _ => None,
        };
        let _ = self.session.list_capture(text.to_owned(), project);
        self.snapshot()
    }

    /// The animated completion: begin, then finish.
    fn complete(&mut self, id: &str) -> View {
        self.session.list_begin_completion(id.to_owned());
        self.session.list_finish_completion(id.to_owned());
        self.snapshot()
    }

    fn complete_now(&mut self, id: &str) -> View {
        self.session
            .list_act_on_task(id.to_owned(), ListTaskCommand::Complete);
        self.snapshot()
    }
}

#[test]
fn the_first_snapshot_shows_all_tasks_with_the_sidebar() {
    let mut client = Client::new(200);
    let view = client.fresh();
    assert_eq!(view.snap.title, "All tasks");
    assert_eq!(view.snap.active_sidebar_id.as_deref(), Some("all"));
    let ids: Vec<&str> = view
        .snap
        .sidebar
        .iter()
        .map(|item| item.id.as_str())
        .collect();
    assert_eq!(
        ids.get(..4),
        Some(&["today", "inbox", "all", "waiting"][..])
    );
    let projects = view
        .snap
        .sidebar
        .iter()
        .filter(|item| matches!(item.kind, crate::common::BridgeSidebarKind::Project { .. }))
        .count();
    assert_eq!(projects, 6);
    assert_eq!(view.count_of("all") as usize, view.rows.len());
    assert_eq!(
        view.added,
        view.rows.len(),
        "a fresh adapter gets every row"
    );
    assert!(view.rows.iter().all(|row| (1..=4).contains(&row.priority)));
    assert!(view.rows.iter().all(|row| !row.title_spans.is_empty()));
    assert_eq!(view.selected(), Some(view.rows[0].id.as_str()));
    assert_eq!(view.snap.notice, None);
}

#[test]
fn keys_move_the_selection_and_clamp_without_resending_rows() {
    let mut client = Client::new(50);
    let all = client.fresh().rows;
    let view = client.send(ListKey::Down);
    assert!(!view.sent, "a selection move sends no rows");
    assert_eq!(view.selected(), Some(all[1].id.as_str()));
    client.send(ListKey::Up);
    let view = client.send(ListKey::Up);
    assert_eq!(view.selected(), Some(all[0].id.as_str()));
    for _ in 0..100 {
        client.send(ListKey::Down);
    }
    let view = client.snapshot();
    assert!(!view.sent);
    assert_eq!(view.selected(), Some(all.last().unwrap().id.as_str()));
    let view = client.select(&all[7].id);
    assert_eq!(view.selected(), Some(all[7].id.as_str()));
    let view = client.select("not-a-ulid");
    assert_eq!(view.selected(), Some(all[7].id.as_str()));
    // A new adapter (revision 0) gets the whole table again.
    let view = client.fresh();
    assert_eq!(view.added, all.len());
    assert_eq!(view.rows, all);
}

#[test]
fn an_animated_completion_moves_on_at_once_and_commits_at_the_end() {
    let mut client = Client::new(50);
    let all = client.fresh().rows;
    client.select(&all[3].id);
    assert!(client.session.list_begin_completion(all[3].id.clone()));
    assert!(
        !client.session.list_begin_completion(all[3].id.clone()),
        "a row already completing does not start again"
    );
    let moving = client.snapshot();
    assert_eq!(
        moving.selected(),
        Some(all[4].id.as_str()),
        "the cursor moves on"
    );
    assert_eq!(
        client.session.list_finish_completion(all[3].id.clone()),
        None
    );
    let view = client.snapshot();
    assert!(view.sent);
    assert_eq!(view.added, 0, "the remaining rows are already in the table");
    assert_eq!(view.rows.len(), all.len() - 1);
    assert!(view.rows.iter().all(|row| row.id != all[3].id));
    assert_eq!(view.selected(), Some(all[4].id.as_str()));
    assert_eq!(view.snap.notice, None);

    // Enter completes the selection at once, as with Reduce Motion.
    let view = client.send(ListKey::Enter);
    assert_eq!(view.rows.len(), all.len() - 2);
    assert_eq!(view.selected(), Some(all[5].id.as_str()));
    let view = client.complete_now(&all[10].id);
    assert_eq!(view.rows.len(), all.len() - 3);
}

#[test]
fn undo_commits_an_animating_completion_first_then_reverses_it() {
    let mut client = Client::new(20);
    let all = client.fresh().rows;
    assert!(client.session.list_begin_completion(all[0].id.clone()));
    assert!(client.session.shell_undo(false));
    let view = client.snapshot();
    assert_eq!(view.rows, all, "the completion was committed, then undone");
    assert!(view.snap.notice.as_deref().unwrap().starts_with("Undid: "));
    // Finishing the animation afterwards is a no-op.
    assert_eq!(
        client.session.list_finish_completion(all[0].id.clone()),
        None
    );
    let view = client.snapshot();
    assert_eq!(view.rows.len(), all.len());
}

#[test]
fn refusals_become_the_notice_with_the_apps_wording() {
    let mut client = Client::new(300);
    let id = client.fresh().rows[0].id.clone();
    client.complete(&id);
    // A row that is gone cannot start completing.
    assert!(!client.session.list_begin_completion(id));

    // Snoozing a delegated task gives the exact R18 wording.
    let waiting = client.choose("waiting");
    assert_ne!(waiting.rows, [], "the fixture delegates some tasks");
    client.send(ListKey::Down);
    let view = client.send(ListKey::Snooze);
    assert_eq!(
        view.snap.notice.as_deref(),
        Some(localized_error(&DomainError::SnoozeWaiting).as_str())
    );
    // The next action clears it.
    assert_eq!(client.send(ListKey::Down).snap.notice, None);

    // Blank composer text is ignored, like an idle composer.
    let view = client.capture("   ");
    assert_eq!(view.snap.notice, None);
}

#[test]
fn sidebar_choices_filter_the_list_and_return_from_other_screens() {
    let mut client = Client::new(300);
    let all = client.fresh();
    let inbox = client.choose("inbox");
    assert_eq!(inbox.snap.title, "Inbox");
    assert_eq!(inbox.snap.active_sidebar_id.as_deref(), Some("inbox"));
    assert_eq!(inbox.rows.len(), inbox.count_of("inbox") as usize);
    assert!(inbox.rows.len() < all.rows.len());
    assert_eq!(inbox.added, 0, "filtering reuses the table");

    let home = all.sidebar_id("Home");
    let project = client.choose(&home);
    assert_eq!(project.snap.title, "Home");
    assert!(
        !project.snap.headings.is_empty(),
        "a project view has headings"
    );
    assert!(
        project
            .snap
            .headings
            .iter()
            .all(|heading| (heading.before_index as usize) < project.rows.len())
    );

    for id in [home.as_str(), "heading:0", "project:nope", "bogus"] {
        let view = client.choose(id);
        assert!(!view.sent, "{id}");
        assert_eq!(view.snap.title, "Home");
    }

    // From another screen, a sidebar click returns to the list.
    client.session.shell_show(BridgeAppMode::Waiting);
    let back = client.choose("all");
    assert_eq!(client.session.shell_snapshot().mode, BridgeAppMode::List);
    assert_eq!(back.rows, all.rows);
    // A project view drops the project from each row's meta, so only those rows
    // come back with their fuller meta; every other row is reused.
    assert_eq!(back.added, project.rows.len());
}

#[test]
fn a_changed_row_replaces_its_slot_so_the_table_never_outgrows_the_tasks() {
    let mut client = Client::new(300);
    let all = client.fresh();
    let tasks = client.table.len();
    assert_eq!(tasks, all.rows.len());
    let home = all.sidebar_id("Home");
    // Each switch re-sends the project's rows (their meta differs), in the
    // slots they already have.
    for _ in 0..5 {
        let project = client.choose(&home);
        assert!(project.added > 0);
        let back = client.choose("all");
        assert_eq!(back.added, project.rows.len());
        assert_eq!(back.rows, all.rows);
    }
    // Edits replace the edited row in place too.
    let id = all.rows[3].id.clone();
    client.select(&id);
    for level in [1, 2, 3, 4, 1] {
        let view = client.send(ListKey::Priority { level });
        assert_eq!(view.added, 1);
        let row = view.rows.iter().find(|row| row.id == id).unwrap();
        assert_eq!(row.priority, level);
    }
    assert_eq!(
        client.table.len(),
        tasks,
        "no slot was added for a known task"
    );
    // A captured task is new to the table: it takes the next slot.
    client.capture("ring the plumber");
    assert_eq!(client.table.len(), tasks + 1);
}

#[test]
fn search_filters_and_escape_clears_it() {
    let mut client = Client::new(300);
    let all = client.fresh();
    let view = client.query("invoice");
    assert_eq!(view.snap.query, "invoice");
    assert_ne!(view.rows, []);
    assert!(view.rows.len() < all.rows.len());
    assert!(view.rows.iter().all(|row| row.title.contains("invoice")));
    let same = client.query("invoice");
    assert!(!same.sent, "an unchanged query rebuilds nothing");
    let cleared = client.send(ListKey::Escape);
    assert_eq!(cleared.snap.query, "");
    assert_eq!(cleared.rows, all.rows);
}

#[test]
fn capture_files_into_the_project_on_screen() {
    let mut client = Client::new(100);
    let all = client.fresh();
    let inbox_before = all.count_of("inbox");

    let view = client.capture("Buy stamps");
    assert_eq!(view.count_of("inbox"), inbox_before + 1);
    assert_eq!(view.added, 1, "only the new row crosses with its text");

    let home = all.sidebar_id("Home");
    let before = client.choose(&home);
    let view = client.capture("Fix the gate");
    assert_eq!(view.rows.len(), before.rows.len() + 1);
    assert!(view.rows.iter().any(|row| row.title == "Fix the gate"));
    assert_eq!(view.count_of(&home), before.count_of(&home) + 1);
    assert_eq!(view.snap.notice, None);
}

#[test]
fn keys_return_their_actions_and_snooze_is_left_to_the_caller() {
    let mut client = Client::new(100);
    let all = client.fresh().rows;
    assert_eq!(client.session.list_handle_key(ListKey::Down, false), None);
    let selected = all[1].id.clone();
    assert_eq!(
        client.session.list_handle_key(ListKey::Snooze, false),
        Some(ListAction::Snooze {
            id: selected.clone()
        })
    );
    let view = client.snapshot();
    assert!(!view.sent, "snooze was not run");
    assert_eq!(
        client.session.list_handle_key(ListKey::CmdK, false),
        Some(ListAction::FocusSearch)
    );
    assert_eq!(
        client.session.list_handle_key(ListKey::Enter, true),
        Some(ListAction::FocusList)
    );
    assert_eq!(
        client.snapshot().rows.len(),
        all.len(),
        "↵ in search completes nothing"
    );
    assert_eq!(client.session.list_snooze(selected.clone()), None);
    let view = client.snapshot();
    assert!(view.rows.iter().all(|row| row.id != selected));
    assert_eq!(
        client.session.list_handle_key(ListKey::Drop, false),
        Some(ListAction::Drop {
            id: view.selected().unwrap().to_owned()
        })
    );
    assert_eq!(client.snapshot().rows.len(), all.len() - 2);
}

#[test]
fn show_snoozed_lists_snoozed_rows_last_and_s_wakes_one() {
    let mut client = Client::new(100);
    let all = client.fresh();
    assert!(!all.snap.show_snoozed);
    assert_eq!(all.snap.snoozed_count, 0);
    let napping = all.rows[1].id.clone();
    assert_eq!(client.session.list_snooze(napping.clone()), None);
    let hidden = client.snapshot();
    assert!(!hidden.snap.show_snoozed);
    assert_eq!(
        hidden.snap.snoozed_count, 1,
        "counted while the toggle is off"
    );
    let awake = hidden.rows.len();

    client.session.list_set_show_snoozed(true);
    let view = client.snapshot();
    assert!(view.snap.show_snoozed);
    assert_eq!(view.snap.snoozed_count, 1);
    assert_eq!(view.rows.len(), awake + 1);
    let last = view.rows.last().unwrap();
    assert_eq!(last.id, napping);
    assert!(
        last.snoozed_label.starts_with("snoozed until "),
        "{}",
        last.snoozed_label
    );
    assert!(
        view.rows[..awake]
            .iter()
            .all(|row| row.snoozed_label.is_empty())
    );

    // `s` on the snoozed row wakes it; it becomes a plain row.
    client.select(&napping);
    assert_eq!(client.session.list_handle_key(ListKey::Snooze, false), None);
    let view = client.snapshot();
    assert_eq!(view.snap.snoozed_count, 0);
    assert!(view.rows.iter().all(|row| row.snoozed_label.is_empty()));
    assert_eq!(view.rows.len(), awake + 1);

    client.session.list_set_show_snoozed(false);
    let view = client.snapshot();
    assert!(!view.snap.show_snoozed);
    assert_eq!(view.rows.len(), awake + 1);
}

#[test]
fn the_snapshot_carries_the_header_picker_and_completion_state() {
    let mut client = Client::new(300);
    let all = client.fresh();
    assert_eq!(all.snap.filter, ListFilter::All);
    assert_eq!(all.snap.project_header, None);
    assert_ne!(all.snap.today_label.len(), 0);
    assert_eq!(all.snap.inbox_count, all.count_of("inbox"));
    assert!(all.snap.wip_cap >= 1);
    assert_eq!(all.snap.completing, Vec::<String>::new());

    let first = all.rows[0].id.clone();
    assert!(client.session.list_begin_completion(first.clone()));
    assert_eq!(client.snapshot().snap.completing, vec![first.clone()]);
    client.session.list_flush_completions();
    let view = client.snapshot();
    assert_eq!(view.snap.completing, Vec::<String>::new());
    assert!(view.rows.iter().all(|row| row.id != first), "flushed");
    assert!(
        client.session.list_finish_completion(first).is_none(),
        "no-op"
    );

    let home = all.sidebar_id("Home");
    let project = client.choose(&home);
    let header = project.snap.project_header.clone().unwrap();
    assert_eq!(format!("project:{}", header.id), home);
    assert_eq!(header.name, "Home");
    assert!(project.snap.headings.iter().all(|heading| {
        heading
            .section_id
            .as_ref()
            .is_none_or(|id| id.parse::<tally_core::SectionId>().is_ok())
    }));

    // The delegate picker, with its people and chase date.
    client.send(ListKey::Down);
    client.send(ListKey::Delegate);
    let picker = client.snapshot().snap.delegate_picker.unwrap();
    assert_ne!(picker.matches.len(), 0);
    assert_ne!(picker.chase_on.len(), 0);
    let name = picker.matches[0].name.clone();
    let prefix: String = name.chars().take(2).collect();
    client
        .session
        .list_delegate_picker_key(ListPickerKey::Text {
            text: prefix.clone(),
        });
    let picker = client.snapshot().snap.delegate_picker.unwrap();
    assert_eq!(picker.query, prefix);
    assert!(picker.matches.iter().any(|person| person.name == name));
    let before = client.snapshot();
    let waiting_before = before.count_of("waiting");
    assert!(
        client
            .session
            .list_delegate_picker_key(ListPickerKey::Confirm)
    );
    let after = client.snapshot();
    assert_eq!(after.snap.delegate_picker, None);
    assert_eq!(after.count_of("waiting"), waiting_before + 1);

    // The delegated task stays selected: it is waiting now, so d refuses.
    client.send(ListKey::Delegate);
    let refused = client.snapshot();
    assert_eq!(
        refused.snap.error.as_deref(),
        Some("That task is already waiting on someone. Pick another task.")
    );
    assert_eq!(refused.snap.notice, refused.snap.error);
    client.choose("inbox");
    client.send(ListKey::Down);
    client.send(ListKey::Delegate);
    assert!(client.snapshot().snap.delegate_picker.is_some());
    client.session.list_close_delegate_picker();
    assert_eq!(client.snapshot().snap.delegate_picker, None);
}

#[test]
fn drops_set_the_app_notice_with_the_previous_project() {
    let mut client = Client::new(300);
    let all = client.fresh();
    let home = all.sidebar_id("Home");
    let home_id = home.trim_start_matches("project:").to_owned();
    let project = client.choose(&home);
    let id = project.rows[0].id.clone();
    let outcome = client
        .session
        .list_drop_task(id.clone(), ListDropTarget::Inbox);
    assert_eq!(
        outcome,
        ListDropOutcome::Moved {
            notice: Some("Removed from Home; still open under All".to_owned())
        }
    );
    let view = client.snapshot();
    assert_eq!(
        view.snap.app_notice.as_deref(),
        Some("Removed from Home; still open under All")
    );
    assert_eq!(
        view.snap.app_notice_kind,
        BridgeNoticeKind::Info,
        "the drop confirmation carries its kind, so it stays info on every screen"
    );
    let shell = client.session.shell_snapshot();
    assert_eq!(shell.notice_kind, BridgeNoticeKind::Info);
    assert_eq!(shell.named_screen_notice_kind, BridgeNoticeKind::Info);
    assert!(
        view.rows.iter().all(|row| row.id != id),
        "left the project view"
    );
    assert_eq!(
        client
            .session
            .list_drop_task(id.clone(), ListDropTarget::Inbox),
        ListDropOutcome::Unchanged
    );
    assert_eq!(client.snapshot().snap.app_notice, None);
    assert_eq!(
        client
            .session
            .list_drop_task(id, ListDropTarget::Project { id: home_id }),
        ListDropOutcome::Moved { notice: None }
    );
    assert_eq!(
        client.snapshot().count_of(&home),
        project.count_of(&home),
        "back in Home"
    );
}

#[test]
fn menu_commands_colour_and_wip_go_through_the_shell() {
    let mut client = Client::new(100);
    let all = client.fresh();
    let id = all.rows[0].id.clone();
    assert!(
        client
            .session
            .list_act_on_task(id.clone(), ListTaskCommand::SetPriority { priority: 1 })
    );
    let view = client.snapshot();
    let row = view.rows.iter().find(|row| row.id == id).unwrap();
    assert_eq!(row.priority, 1);
    assert_eq!(view.added, 1, "only the changed row crosses again");

    let home = all.sidebar_id("Home");
    let project = home.trim_start_matches("project:").to_owned();
    assert_eq!(
        client
            .session
            .list_set_project_color(project.clone(), Some("#A9483A".to_owned())),
        None
    );
    let colour = client
        .snapshot()
        .snap
        .sidebar
        .iter()
        .find(|item| item.id == home)
        .unwrap()
        .color
        .clone();
    assert_eq!(colour.as_deref(), Some("#A9483A"));
    assert!(
        client
            .session
            .list_set_project_color(project, Some("red".to_owned()))
            .is_some()
    );

    let cap = client.snapshot().snap.wip_cap;
    assert!(client.session.list_adjust_wip_cap(1));
    assert_eq!(client.snapshot().snap.wip_cap, cap + 1);

    let refusal = client.session.list_capture("   ".to_owned(), None);
    assert_eq!(refusal, Ok(()), "blank text is ignored");
}

#[test]
fn inline_section_and_rename_go_through_the_shell() {
    let mut client = Client::new(100);
    let all = client.fresh();
    let home = all.sidebar_id("Home");
    let project = home.trim_start_matches("project:").to_owned();
    assert!(client.session.list_choose_sidebar(home.clone()));
    let before = client.snapshot();

    assert_eq!(
        client
            .session
            .list_insert_section(project.clone(), "Zinnia".to_owned(), None),
        None
    );
    let view = client.snapshot();
    assert_ne!(view.snap.rows_revision, before.snap.rows_revision);
    let first = view.snap.headings.first().unwrap();
    assert_eq!(first.name, "Zinnia", "the empty section heads the list");
    assert_eq!(first.before_index, 0);
    let zinnia = first.section_id.clone();

    assert_eq!(
        client
            .session
            .list_insert_section(project.clone(), "Quartz".to_owned(), zinnia),
        None
    );
    let names: Vec<String> = client
        .snapshot()
        .snap
        .headings
        .iter()
        .take(2)
        .map(|heading| heading.name.clone())
        .collect();
    assert_eq!(names, ["Zinnia", "Quartz"]);
    assert_eq!(
        client
            .session
            .list_insert_section(project.clone(), "Two words".to_owned(), None),
        None,
        "a spaced name is a name"
    );
    assert!(
        client
            .session
            .list_insert_section(project.clone(), "two  WORDS".to_owned(), None)
            .is_some(),
        "duplicates compare after collapsing spaces"
    );

    assert_eq!(
        client
            .session
            .list_rename_project(project.clone(), "House".to_owned()),
        None
    );
    let view = client.snapshot();
    assert!(
        view.snap
            .sidebar
            .iter()
            .any(|item| item.id == home && item.label == "House")
    );
    assert_eq!(
        view.snap
            .project_header
            .as_ref()
            .map(|header| header.name.as_str()),
        Some("House")
    );
    assert_eq!(
        client
            .session
            .list_rename_project(project, "Our house".to_owned()),
        None
    );
    assert!(
        client
            .snapshot()
            .snap
            .sidebar
            .iter()
            .any(|item| item.id == home && item.label == "Our house")
    );
}

#[test]
fn dragged_projects_sections_and_tasks_go_through_the_shell() {
    let mut client = Client::new(100);
    let all = client.fresh();
    let projects: Vec<String> = all
        .snap
        .sidebar
        .iter()
        .filter(|item| item.id.starts_with("project:"))
        .map(|item| item.id.clone())
        .collect();
    let id = |sidebar: &str| sidebar.trim_start_matches("project:").to_owned();
    let last = projects.last().unwrap().clone();
    assert_eq!(
        client
            .session
            .list_move_project(id(&last), None, Some(id(&projects[0]))),
        None
    );
    let order: Vec<String> = client
        .snapshot()
        .snap
        .sidebar
        .iter()
        .filter(|item| item.id.starts_with("project:"))
        .map(|item| item.id.clone())
        .collect();
    assert_eq!(order.first(), Some(&last), "the dragged project leads");

    let home = all.sidebar_id("Home");
    assert!(client.session.list_choose_sidebar(home));
    let view = client.snapshot();
    let sections: Vec<String> = view
        .snap
        .headings
        .iter()
        .filter_map(|heading| heading.section_id.clone())
        .collect();
    assert!(sections.len() >= 2, "Home has sections");
    let moved = sections.last().unwrap().clone();
    assert_eq!(client.session.list_move_section(moved.clone(), 0), None);
    let view = client.snapshot();
    assert_eq!(view.snap.headings[0].section_id.as_ref(), Some(&moved));

    let task = view.rows[0].id.clone();
    let target = view
        .snap
        .headings
        .iter()
        .rev()
        .find_map(|heading| heading.section_id.clone())
        .unwrap();
    assert_eq!(
        client
            .session
            .list_assign_section(task.clone(), Some(target.clone())),
        None
    );
    let view = client.snapshot();
    let at = view.rows.iter().position(|row| row.id == task).unwrap();
    let owner = view
        .snap
        .headings
        .iter()
        .rfind(|heading| heading.before_index as usize <= at)
        .and_then(|heading| heading.section_id.clone());
    assert_eq!(
        owner,
        Some(target),
        "the task now sits under its new section"
    );
    assert_eq!(client.session.list_assign_section(task, None), None);
}

#[test]
fn quick_dates_set_clear_and_refuse_through_the_shell() {
    let mut client = Client::new(30);
    let all = client.fresh();
    let id = all.rows[0].id.clone();
    let due = |client: &mut Client| {
        client
            .session
            .run({
                let id = id.clone();
                move |state| {
                    let task = state.shell.controller.as_ref()?.get(id.parse().ok()?)?;
                    Some((task.due_on, task.deadline_on))
                }
            })
            .flatten()
    };
    assert_eq!(
        client
            .session
            .list_set_date(id.clone(), false, Some("2030-01-15".to_owned())),
        None
    );
    assert_eq!(
        due(&mut client),
        Some((Some("2030-01-15".parse().unwrap()), None))
    );
    assert_eq!(
        client
            .session
            .list_set_date(id.clone(), true, Some("2030-01-10".to_owned())),
        None
    );
    assert_eq!(
        due(&mut client),
        Some((None, Some("2030-01-10".parse().unwrap()))),
        "an earlier deadline clears the due date"
    );
    assert!(
        client
            .session
            .list_set_date(id.clone(), false, Some("2030-02-01".to_owned()))
            .is_some(),
        "a due date after the deadline is refused"
    );
    assert!(
        client
            .session
            .list_set_date(id.clone(), false, Some("someday".to_owned()))
            .is_some()
    );
    assert_eq!(client.session.list_set_date(id.clone(), true, None), None);
    assert_eq!(due(&mut client), Some((None, None)));
}

#[test]
fn the_today_composer_files_tasks_due_today() {
    let mut client = Client::new(10);
    let all = client.fresh();
    let due_of = |client: &Client, title: &str| {
        let title = title.to_owned();
        client
            .session
            .run(move |state| {
                let controller = state.shell.controller.as_ref()?;
                let today = controller.today();
                let task = controller
                    .tasks(&tally_core::Query::new(controller.now()))
                    .into_iter()
                    .find(|task| task.title == title)?;
                Some(task.due_on == Some(today))
            })
            .flatten()
    };
    assert!(client.session.list_choose_sidebar(all.sidebar_id("Today")));
    client
        .session
        .list_capture("ring the plumber".to_owned(), None)
        .unwrap();
    assert_eq!(
        due_of(&client, "ring the plumber"),
        Some(true),
        "due today on Today"
    );
    let view = client.snapshot();
    assert!(
        view.rows.iter().any(|row| row.title == "ring the plumber"),
        "and it shows in the Today list"
    );

    assert!(
        client
            .session
            .list_choose_sidebar(all.sidebar_id("All tasks"))
    );
    client
        .session
        .list_capture("ring the electrician".to_owned(), None)
        .unwrap();
    assert_eq!(
        due_of(&client, "ring the electrician"),
        Some(false),
        "undated elsewhere"
    );
}

/// Splits a completion at 50k rows into its Rust-side phases. Run with
/// `cargo test --release -p tally-ffi -- --ignored --nocapture phases`.
#[test]
#[ignore = "a measurement, not a check; slow in debug builds"]
fn phases_of_a_completion_at_50k() {
    use std::time::Instant;
    let client = Client::new(50_000);
    let report = client.session.run(|state| {
        let ms = |started: Instant| started.elapsed().as_secs_f64() * 1000.0;
        let started = Instant::now();
        let first = state.screens.list.build(&state.shell, 0);
        let mut lines = vec![format!("first snapshot {:.2}ms", ms(started))];
        let revision = first.rows_revision;
        for round in 0..5 {
            let id = state.shell.view_model.rows[round * 7];
            let started = Instant::now();
            state.shell.begin_completion(id);
            state.shell.finish_completion(id);
            let commit = ms(started);
            let started = Instant::now();
            let snap = state.screens.list.build(&state.shell, revision);
            let rows = snap.rows.unwrap();
            lines.push(format!(
                "complete: commit+refresh {commit:.2}ms · snapshot {:.2}ms ({} order, {} added)",
                ms(started),
                rows.order.len(),
                rows.added.len()
            ));
        }
        // The same commit split into its parts: the store write, the list
        // refresh a write now does (`refresh_after_write`, list visible), and
        // what rebuilding every screen (`refresh_all_screens`) would cost.
        for round in 0..3 {
            let id = state.shell.view_model.rows[round * 11];
            let started = Instant::now();
            let _ = state
                .shell
                .controller
                .as_mut()
                .unwrap()
                .dispatch(Command::Complete(id));
            let write = ms(started);
            let started = Instant::now();
            state.shell.refresh_after_write();
            let after_write = ms(started);
            let started = Instant::now();
            state.shell.refresh_all_screens();
            let all = ms(started);
            lines.push(format!(
                "split: write {write:.2}ms · refresh_after_write {after_write:.2}ms · all screens {all:.2}ms"
            ));
        }
        lines
    });
    for line in report.unwrap() {
        eprintln!("phases: {line}");
    }
}

/// Times the calls a held ↓ makes at 50k rows, inside the worker and over
/// the bridge. Run with
/// `cargo test --release -p tally-ffi -- --ignored --nocapture held_down`.
#[test]
#[ignore = "a measurement, not a check; slow in debug builds"]
fn held_down_at_50k() {
    use std::time::Instant;
    let mut client = Client::new(50_000);
    client.fresh();
    let report = client.session.run(|state| {
        let ms = |started: Instant| started.elapsed().as_secs_f64() * 1000.0;
        let mut lines = Vec::new();
        let revision = state.screens.list.rows_revision;
        let started = Instant::now();
        for _ in 0..100 {
            state
                .shell
                .list_handle_key(tally_viewmodel::view_model::ViewKey::Down, false);
        }
        lines.push(format!("handle_key down {:.3}ms each", ms(started) / 100.0));
        let started = Instant::now();
        for _ in 0..100 {
            state.screens.list.build(&state.shell, revision);
        }
        lines.push(format!(
            "build without rows {:.3}ms each",
            ms(started) / 100.0
        ));
        let started = Instant::now();
        for _ in 0..100 {
            state.shell.list_today_label();
        }
        lines.push(format!("today label {:.3}ms each", ms(started) / 100.0));
        lines
    });
    for line in report.unwrap() {
        eprintln!("held: {line}");
    }
    let started = Instant::now();
    for _ in 0..100 {
        client.session.list_handle_key(ListKey::Down, false);
        client.session.list_snapshot(client.revision);
    }
    eprintln!(
        "held: over the bridge, key + snapshot {:.3}ms each",
        started.elapsed().as_secs_f64() * 10.0
    );
}

/// Times typing a search into the list at 50k tasks and erasing it again:
/// each keystroke's refilter, then the snapshot that carries the new rows.
/// Run with
/// `cargo test --release -p tally-ffi -- --ignored --nocapture typing_a_query`.
#[test]
#[ignore = "a measurement, not a check; slow in debug builds"]
fn typing_a_query_at_50k() {
    use std::time::Instant;
    const TYPED: &str = "review the";
    let mut client = Client::new(50_000);
    client.fresh();
    // Every prefix as it is typed, then each shorter one as it is erased.
    let mut queries: Vec<String> = (1..=TYPED.len())
        .map(|end| TYPED[..end].to_owned())
        .collect();
    queries.extend((0..TYPED.len()).rev().map(|end| TYPED[..end].to_owned()));
    let keystrokes = f64::from(u32::try_from(queries.len()).unwrap());
    let worker_queries = queries.clone();
    let report = client.session.run(move |state| {
        let ms = |started: Instant| started.elapsed().as_secs_f64() * 1000.0;
        let mut revision = state.screens.list.rows_revision;
        let (mut set, mut build) = (0.0, 0.0);
        for query in &worker_queries {
            let started = Instant::now();
            state.shell.list_set_query(query);
            set += ms(started);
            let started = Instant::now();
            revision = state
                .screens
                .list
                .build(&state.shell, revision)
                .rows_revision;
            build += ms(started);
        }
        vec![
            format!("set_query {:.3}ms each", set / keystrokes),
            format!("snapshot {:.3}ms each", build / keystrokes),
        ]
    });
    for line in report.unwrap() {
        eprintln!("typing: {line}");
    }
    let started = Instant::now();
    for query in queries {
        client.session.list_set_query(query);
        client.snapshot();
    }
    eprintln!(
        "typing: over the bridge, set_query + snapshot {:.3}ms each",
        started.elapsed().as_secs_f64() * 1000.0 / keystrokes
    );
}

#[test]
fn a_repeating_row_carries_its_label_and_a_plain_one_none() {
    let mut client = Client::new(0);
    client.fresh();
    client.capture("water the plants *every 3 days");
    let view = client.capture("file the taxes");
    let label = |title: &str| {
        view.rows
            .iter()
            .find(|row| row.title == title)
            .map(|row| row.repeat_label.clone())
    };
    assert_eq!(label("water the plants").as_deref(), Some("every 3 days"));
    assert_eq!(label("file the taxes").as_deref(), Some(""));
}

#[test]
fn completing_or_dropping_a_repeating_row_sets_the_next_on_app_notice() {
    let mut client = Client::new(0);
    client.fresh();
    for (index, key) in [ListKey::Enter, ListKey::Drop].into_iter().enumerate() {
        let title = format!("water plant {index}");
        let view = client.capture(&format!("{title} *every 3 days"));
        let id = view
            .rows
            .iter()
            .find(|row| row.title == title)
            .unwrap()
            .id
            .clone();
        client.select(&id);
        let view = client.send(key);
        let notice = view.snap.app_notice.unwrap_or_default();
        assert!(notice.contains(&title), "{notice}");
        assert!(notice.contains(" · next on "), "{notice}");
        assert_eq!(view.snap.app_notice_kind, BridgeNoticeKind::Info);
    }
    // The animated path: begin, then finish 460 ms later.
    let view = client.capture("water the fern *every 3 days");
    let id = view
        .rows
        .iter()
        .find(|row| row.title == "water the fern")
        .unwrap()
        .id
        .clone();
    let view = client.complete(&id);
    let notice = view.snap.app_notice.unwrap_or_default();
    assert!(
        notice.contains("water the fern") && notice.contains(" · next on "),
        "{notice}"
    );
}
