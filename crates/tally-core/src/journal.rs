//! Row sets that remember what a command touched, for the undo journal.
//!
//! A command's undo entry is the difference between the rows before and after
//! it. Instead of copying every row before each command and comparing them all
//! afterwards, a journalled collection records a row's value the first time a
//! running command writes it. The entry then compares only those rows, so its
//! cost follows what the command touched rather than how much history the app
//! holds.
//!
//! Every write goes through these types, which hand out no unrecorded mutable
//! access, so no effect can escape the journal.
#![allow(
    clippy::redundant_pub_crate,
    reason = "the module is private; `unreachable_pub` rejects plain `pub` here"
)]

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt;
use std::hash::Hash;
use std::ops::Deref;

use crate::day::{Block, BlockId, HeldId, HeldItem};

/// A row with a stable identity the journal keys on.
pub(crate) trait Row: Clone + PartialEq {
    /// The row's identifier.
    type Id: Copy + Eq + Hash + Ord;

    /// Returns the row's identifier.
    fn row_id(&self) -> Self::Id;
}

impl Row for Block {
    type Id = BlockId;

    fn row_id(&self) -> BlockId {
        self.id
    }
}

impl Row for HeldItem {
    type Id = HeldId;

    fn row_id(&self) -> HeldId {
        self.id
    }
}

/// One row a command changed: its value before and after, [`None`] when it
/// did not exist on that side. The two sides always differ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RowChange<Id, T> {
    /// The row's identifier.
    pub(crate) id: Id,
    /// The value before the command, or [`None`] when the command created it.
    pub(crate) before: Option<T>,
    /// The value after the command, or [`None`] when the command deleted it.
    pub(crate) after: Option<T>,
}

/// Pairs every journalled pre-image with the row's current value, drops the
/// rows that ended where they started, and orders the rest by id.
pub(crate) fn sorted_changes<'a, Id, T>(
    journal: HashMap<Id, Option<T>>,
    current: impl Fn(Id) -> Option<&'a T>,
) -> Vec<RowChange<Id, T>>
where
    Id: Ord + Copy,
    T: PartialEq + Clone + 'a,
{
    let mut changes: Vec<RowChange<Id, T>> = journal
        .into_iter()
        .filter_map(|(id, before)| {
            let after = current(id);
            (before.as_ref() != after).then(|| RowChange {
                id,
                before,
                after: after.cloned(),
            })
        })
        .collect();
    changes.sort_unstable_by_key(|change| change.id);
    changes
}

/// A list of rows whose writes a running command journals.
///
/// Reads see a plain slice. Writes go through methods that record each row's
/// pre-image the first time it is touched while a journal runs.
pub(crate) struct Rows<T: Row> {
    items: Vec<T>,
    journal: Option<HashMap<T::Id, Option<T>>>,
}

impl<T: Row> fmt::Debug for Rows<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Rows")
            .field("len", &self.items.len())
            .field("journalling", &self.journal.is_some())
            .finish()
    }
}

impl<T: Row> Deref for Rows<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.items
    }
}

impl<T: Row> From<Vec<T>> for Rows<T> {
    fn from(items: Vec<T>) -> Self {
        Self {
            items,
            journal: None,
        }
    }
}

impl<T: Row> Rows<T> {
    /// Starts recording the pre-image of every row written from now on,
    /// dropping any journal already running.
    pub(crate) fn begin_journal(&mut self) {
        self.journal = Some(HashMap::new());
    }

    /// Stops recording and returns the rows written since
    /// [`begin_journal`](Self::begin_journal) whose value changed, by id.
    pub(crate) fn take_changes(&mut self) -> Vec<RowChange<T::Id, T>> {
        let journal = self.journal.take().unwrap_or_default();
        if journal.is_empty() {
            return Vec::new();
        }
        let mut current: HashMap<T::Id, &T> = HashMap::with_capacity(journal.len());
        for item in &self.items {
            let id = item.row_id();
            if journal.contains_key(&id) {
                current.entry(id).or_insert(item);
            }
        }
        sorted_changes(journal, |id| current.get(&id).copied())
    }

    /// Records `id`'s current value the first time a running journal sees it.
    fn touch(&mut self, id: T::Id) {
        let Some(journal) = self.journal.as_mut() else {
            return;
        };
        if let Entry::Vacant(slot) = journal.entry(id) {
            slot.insert(self.items.iter().find(|item| item.row_id() == id).cloned());
        }
    }

    /// Appends `item`.
    pub(crate) fn push(&mut self, item: T) {
        self.touch(item.row_id());
        self.items.push(item);
    }

    /// Replaces the row with `item`'s id, or appends `item` when none has it.
    pub(crate) fn upsert(&mut self, item: T) {
        let id = item.row_id();
        self.touch(id);
        if let Some(slot) = self.items.iter_mut().find(|other| other.row_id() == id) {
            *slot = item;
        } else {
            self.items.push(item);
        }
    }

    /// Returns the row with `id` for writing, journalling it first.
    pub(crate) fn get_mut(&mut self, id: T::Id) -> Option<&mut T> {
        self.touch(id);
        self.items.iter_mut().find(|item| item.row_id() == id)
    }

    /// Applies `change` to every row `matches` accepts, journalling each one.
    pub(crate) fn update_where(
        &mut self,
        mut matches: impl FnMut(&T) -> bool,
        mut change: impl FnMut(&mut T),
    ) {
        let journal = &mut self.journal;
        for item in self.items.iter_mut().filter(|item| matches(item)) {
            if let Some(journal) = journal.as_mut() {
                journal
                    .entry(item.row_id())
                    .or_insert_with(|| Some(item.clone()));
            }
            change(item);
        }
    }

    /// Keeps only the rows `keep` accepts, journalling each one removed.
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&T) -> bool) {
        let journal = &mut self.journal;
        self.items.retain(|item| {
            let kept = keep(item);
            if !kept && let Some(journal) = journal.as_mut() {
                journal
                    .entry(item.row_id())
                    .or_insert_with(|| Some(item.clone()));
            }
            kept
        });
    }

    /// Sorts the rows by `key`. Order is not journalled: the journal compares
    /// rows by id, so reordering changes nothing it records.
    pub(crate) fn sort_by_key<K: Ord>(&mut self, key: impl FnMut(&T) -> K) {
        self.items.sort_by_key(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::ts;

    fn item(at: i64) -> HeldItem {
        HeldItem {
            id: HeldId::new(),
            task_id: crate::ids::TaskId::new(),
            arrived_at: ts(at),
            expires_at: ts(at + 100),
            proposed_action: crate::day::ProposedAction::Defer,
            created_at: ts(at),
        }
    }

    #[test]
    fn nothing_is_recorded_without_a_running_journal() {
        let mut rows = Rows::from(vec![item(1)]);
        rows.push(item(2));
        rows.retain(|_| false);
        assert_eq!(rows.take_changes().len(), 0);
    }

    #[test]
    fn a_journal_reports_only_rows_that_changed_ordered_by_id() {
        let kept = item(1);
        let edited = item(2);
        let removed = item(3);
        let mut rows = Rows::from(vec![kept.clone(), edited.clone(), removed.clone()]);
        rows.begin_journal();

        let added = item(4);
        rows.push(added.clone());
        let mut moved = edited.clone();
        moved.expires_at = ts(999);
        rows.upsert(moved.clone());
        rows.retain(|row| row.id != removed.id);
        // Touched but written back unchanged: not a change.
        rows.upsert(kept);
        // Created and deleted inside one command: not a change either.
        let transient = item(5);
        rows.push(transient.clone());
        rows.retain(|row| row.id != transient.id);

        let mut expected = vec![
            RowChange {
                id: added.id,
                before: None,
                after: Some(added),
            },
            RowChange {
                id: edited.id,
                before: Some(edited),
                after: Some(moved),
            },
            RowChange {
                id: removed.id,
                before: Some(removed.clone()),
                after: None,
            },
        ];
        expected.sort_by_key(|change| change.id);
        assert_eq!(rows.take_changes(), expected);
        assert_eq!(rows.take_changes().len(), 0, "taking ends the journal");
    }

    #[test]
    fn the_first_pre_image_wins() {
        let row = item(1);
        let mut rows = Rows::from(vec![row.clone()]);
        rows.begin_journal();
        rows.update_where(|_| true, |row| row.expires_at = ts(500));
        if let Some(slot) = rows.get_mut(row.id) {
            slot.expires_at = ts(600);
        }
        let changes = rows.take_changes();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].before.as_ref(), Some(&row));
        assert_eq!(
            changes[0].after.as_ref().map(|r| r.expires_at),
            Some(ts(600))
        );
    }
}
