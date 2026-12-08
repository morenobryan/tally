//! Day planning: time blocks, the weekday template, and the held lane.

use std::fmt;
use std::str::FromStr;

use jiff::civil::Weekday;
use serde::{Deserialize, Serialize};
use ulid::{DecodeError, Ulid};

use crate::entities::{ProjectId, SectionId};
use crate::error::DomainError;
use crate::ids::{TaskId, next_ulid};
use crate::time::{LocalDate, Timestamp};

/// The last representable minute in a day: one past 23:59.
pub(crate) const END_OF_DAY: u16 = 1440;

/// A stable, sortable identifier for a time block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BlockId(pub Ulid);

impl BlockId {
    /// Generates a new identifier, monotonic within this process session.
    #[must_use]
    pub fn new() -> Self {
        Self(next_ulid())
    }
}

impl Default for BlockId {
    fn default() -> Self {
        Self::new()
    }
}

impl From<Ulid> for BlockId {
    fn from(ulid: Ulid) -> Self {
        Self(ulid)
    }
}

impl From<BlockId> for Ulid {
    fn from(id: BlockId) -> Self {
        id.0
    }
}

impl fmt::Display for BlockId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for BlockId {
    type Err = DecodeError;

    fn from_str(encoded: &str) -> Result<Self, Self::Err> {
        Ulid::from_string(encoded).map(Self)
    }
}

/// The type of work a block is meant to hold.
///
/// The discriminants are the storage values written by the store.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
#[repr(u8)]
pub enum BlockKind {
    /// Focused, long-form work.
    Deep = 0,
    /// Interrupt-driven work.
    Reactive = 1,
    /// Routine upkeep; the default.
    #[default]
    Admin = 2,
}

impl BlockKind {
    /// Returns the storage value, 0 through 2.
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// Converts a storage value of 0 through 2 back to a block kind.
    #[must_use]
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Deep),
            1 => Some(Self::Reactive),
            2 => Some(Self::Admin),
            _ => None,
        }
    }
}

/// Whether the planner may move a block on its own.
///
/// The discriminants are the storage values written by the store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[repr(u8)]
pub enum Flexibility {
    /// The manager placed it; the planner never moves it.
    Committed = 0,
    /// The planner may re-flow it.
    Flexible = 1,
}

impl Flexibility {
    /// Returns the storage value, 0 or 1.
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// Converts a storage value of 0 or 1 back to a flexibility.
    #[must_use]
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Committed),
            1 => Some(Self::Flexible),
            _ => None,
        }
    }
}

/// Whether a task's preferred block on a date can take it, and if not, why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreferredBlockFit {
    /// The block exists and has room for the task.
    Takes(BlockId),
    /// No block starts at the preferred time that day.
    Missing,
    /// The block at the preferred time is of this other kind.
    OtherKind(BlockKind),
    /// The block is committed to its kind and does not take the task's kind.
    Refuses,
    /// The block has no room left for the task's minutes.
    Full,
    /// The block is today and already ended.
    Ended,
}

/// One committed interval on a calendar date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    /// Stable identifier.
    pub id: BlockId,
    /// Local date the block belongs to.
    pub date: LocalDate,
    /// First minute of the block, counted from local midnight.
    pub start_min: u16,
    /// One past the last minute of the block, counted from local midnight.
    pub end_min: u16,
    /// Type of work the block is meant to hold.
    pub kind: BlockKind,
    /// Project the block focuses on, if any.
    pub project_id: Option<ProjectId>,
    /// Section within [`Block::project_id`], if any.
    pub section_id: Option<SectionId>,
    /// Whether the planner may move the block.
    pub flexibility: Flexibility,
    /// Optional plain-text note.
    pub note: Option<String>,
    /// Audit instant for creation.
    pub created_at: Timestamp,
}

impl Block {
    /// Creates an empty block spanning `start_min` to `end_min`.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::InvalidBlockTime`] when `start_min` is not before
    /// `end_min`, or when `end_min` is past the end of the day.
    pub fn new(
        date: LocalDate,
        start_min: u16,
        end_min: u16,
        kind: BlockKind,
        flexibility: Flexibility,
        now: Timestamp,
    ) -> Result<Self, DomainError> {
        validate_times(start_min, end_min)?;
        Ok(Self {
            id: BlockId::new(),
            date,
            start_min,
            end_min,
            kind,
            project_id: None,
            section_id: None,
            flexibility,
            note: None,
            created_at: now,
        })
    }

    /// Returns the block's length in minutes.
    #[must_use]
    pub const fn duration_min(&self) -> u16 {
        self.end_min.saturating_sub(self.start_min)
    }

    /// Returns whether `minute` falls inside the half-open block interval.
    #[must_use]
    pub const fn contains(&self, minute: u16) -> bool {
        self.start_min <= minute && minute < self.end_min
    }

    /// Moves the block to `start_min` through `end_min`.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::InvalidBlockTime`] when `start_min` is not before
    /// `end_min`, or when `end_min` is past the end of the day. The block is
    /// unchanged on error.
    pub fn set_times(&mut self, start_min: u16, end_min: u16) -> Result<(), DomainError> {
        validate_times(start_min, end_min)?;
        self.start_min = start_min;
        self.end_min = end_min;
        Ok(())
    }
}

/// Returns whether two blocks fall on the same date and share a minute.
///
/// Blocks that merely touch endpoints, such as 09:00–10:00 and 10:00–11:00, do
/// not overlap.
#[must_use]
pub fn blocks_overlap(a: &Block, b: &Block) -> bool {
    a.date == b.date && a.start_min.max(b.start_min) < a.end_min.min(b.end_min)
}

const fn validate_times(start_min: u16, end_min: u16) -> Result<(), DomainError> {
    if start_min >= end_min || end_min > END_OF_DAY {
        return Err(DomainError::InvalidBlockTime);
    }
    Ok(())
}

/// One entry in a weekday's default day template.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateBlock {
    /// First minute of the block, counted from local midnight.
    pub start_min: u16,
    /// One past the last minute of the block, counted from local midnight.
    pub end_min: u16,
    /// Type of work the block is meant to hold.
    pub kind: BlockKind,
    /// Whether the planner may move the block.
    pub flexibility: Flexibility,
    /// Order within the weekday, starting at zero.
    pub position: u16,
}

/// Returns the default day template for `weekday`.
///
/// Monday through Friday share the same four blocks; Saturday and Sunday have
/// no template.
#[must_use]
pub fn default_template(weekday: Weekday) -> Vec<TemplateBlock> {
    if matches!(weekday, Weekday::Saturday | Weekday::Sunday) {
        return Vec::new();
    }
    vec![
        TemplateBlock {
            start_min: 540,
            end_min: 660,
            kind: BlockKind::Deep,
            flexibility: Flexibility::Committed,
            position: 0,
        },
        TemplateBlock {
            start_min: 660,
            end_min: 720,
            kind: BlockKind::Reactive,
            flexibility: Flexibility::Flexible,
            position: 1,
        },
        TemplateBlock {
            start_min: 780,
            end_min: 900,
            kind: BlockKind::Deep,
            flexibility: Flexibility::Committed,
            position: 2,
        },
        TemplateBlock {
            start_min: 900,
            end_min: 1020,
            kind: BlockKind::Admin,
            flexibility: Flexibility::Flexible,
            position: 3,
        },
    ]
}

/// A stable, sortable identifier for a held item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct HeldId(pub Ulid);

impl HeldId {
    /// Generates a new identifier, monotonic within this process session.
    #[must_use]
    pub fn new() -> Self {
        Self(next_ulid())
    }
}

impl Default for HeldId {
    fn default() -> Self {
        Self::new()
    }
}

impl From<Ulid> for HeldId {
    fn from(ulid: Ulid) -> Self {
        Self(ulid)
    }
}

impl From<HeldId> for Ulid {
    fn from(id: HeldId) -> Self {
        id.0
    }
}

impl fmt::Display for HeldId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for HeldId {
    type Err = DecodeError;

    fn from_str(encoded: &str) -> Result<Self, Self::Err> {
        Ulid::from_string(encoded).map(Self)
    }
}

/// What resolving a held item would do to the plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProposedAction {
    /// Displace the cheapest planned tasks to make room now.
    Swap,
    /// Move the task to the next compatible free slot.
    Defer,
}

/// An interruption waiting on the manager before it changes the plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldItem {
    /// Stable identifier.
    pub id: HeldId,
    /// Task that arrived.
    pub task_id: TaskId,
    /// Instant the task entered the held lane.
    pub arrived_at: Timestamp,
    /// Instant the item stops waiting and auto-defers.
    pub expires_at: Timestamp,
    /// Action offered when the item is resolved.
    pub proposed_action: ProposedAction,
    /// Audit instant for creation.
    pub created_at: Timestamp,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::DomainError;
    use crate::test_support::{date, ts};
    use crate::time::LocalDate;

    fn block(day: LocalDate, start_min: u16, end_min: u16) -> Block {
        Block::new(
            day,
            start_min,
            end_min,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap()
    }

    #[test]
    fn block_times_are_validated() {
        assert!(
            Block::new(
                date(2026, 12, 1),
                540,
                660,
                BlockKind::Deep,
                Flexibility::Committed,
                ts(1)
            )
            .is_ok()
        );
        assert!(matches!(
            Block::new(
                date(2026, 12, 1),
                660,
                660,
                BlockKind::Deep,
                Flexibility::Committed,
                ts(1)
            ),
            Err(DomainError::InvalidBlockTime)
        ));
        assert!(matches!(
            Block::new(
                date(2026, 12, 1),
                700,
                600,
                BlockKind::Deep,
                Flexibility::Committed,
                ts(1)
            ),
            Err(DomainError::InvalidBlockTime)
        ));
        assert!(matches!(
            Block::new(
                date(2026, 12, 1),
                540,
                1441,
                BlockKind::Deep,
                Flexibility::Committed,
                ts(1)
            ),
            Err(DomainError::InvalidBlockTime)
        ));
        assert!(
            Block::new(
                date(2026, 12, 1),
                0,
                1440,
                BlockKind::Deep,
                Flexibility::Committed,
                ts(1)
            )
            .is_ok()
        );
    }

    #[test]
    fn set_times_revalidates_and_leaves_the_block_unchanged_on_error() {
        let mut b = block(date(2026, 12, 1), 540, 600);
        assert_eq!(b.set_times(600, 640), Ok(()));
        assert_eq!((b.start_min, b.end_min), (600, 640));
        assert!(matches!(
            b.set_times(640, 640),
            Err(DomainError::InvalidBlockTime)
        ));
        assert_eq!((b.start_min, b.end_min), (600, 640));
        assert!(matches!(
            b.set_times(0, 1441),
            Err(DomainError::InvalidBlockTime)
        ));
        assert_eq!((b.start_min, b.end_min), (600, 640));
    }

    #[test]
    fn touching_blocks_do_not_overlap_but_intersecting_ones_do() {
        let a = block(date(2026, 12, 1), 540, 600);
        let b = block(date(2026, 12, 1), 600, 660);
        let c = block(date(2026, 12, 1), 590, 650);
        assert!(!blocks_overlap(&a, &b));
        assert!(!blocks_overlap(&b, &a));
        assert!(blocks_overlap(&a, &c));
        assert!(blocks_overlap(&c, &a));
    }

    #[test]
    fn blocks_on_different_dates_never_overlap() {
        let a = block(date(2026, 12, 1), 540, 600);
        let b = block(date(2026, 12, 2), 540, 600);
        assert!(!blocks_overlap(&a, &b));
    }

    #[test]
    fn duration_and_contains_use_half_open_minutes() {
        let b = block(date(2026, 12, 1), 540, 660);
        assert_eq!(b.duration_min(), 120);
        assert!(!b.contains(539));
        assert!(b.contains(540));
        assert!(b.contains(659));
        assert!(!b.contains(660));
    }

    #[test]
    fn weekday_template_matches_the_ruling() {
        let t = default_template(jiff::civil::Weekday::Monday);
        assert_eq!(t.len(), 4);
        assert_eq!((t[0].start_min, t[0].end_min), (540, 660));
        assert_eq!(t[0].flexibility, Flexibility::Committed);
        assert_eq!(default_template(jiff::civil::Weekday::Saturday), Vec::new());
    }

    #[test]
    fn template_is_identical_for_every_weekday_and_empty_on_weekends() {
        use jiff::civil::Weekday;

        let monday = default_template(Weekday::Monday);
        assert_eq!(monday.len(), 4);
        let pinned = [
            (540, 660, BlockKind::Deep, Flexibility::Committed),
            (660, 720, BlockKind::Reactive, Flexibility::Flexible),
            (780, 900, BlockKind::Deep, Flexibility::Committed),
            (900, 1020, BlockKind::Admin, Flexibility::Flexible),
        ];
        for (position, template) in monday.iter().enumerate() {
            assert_eq!(usize::from(template.position), position);
            assert_eq!(
                (
                    template.start_min,
                    template.end_min,
                    template.kind,
                    template.flexibility
                ),
                pinned[position]
            );
        }
        for weekday in [
            Weekday::Tuesday,
            Weekday::Wednesday,
            Weekday::Thursday,
            Weekday::Friday,
        ] {
            assert_eq!(default_template(weekday), monday);
        }
        for weekday in [Weekday::Saturday, Weekday::Sunday] {
            assert_eq!(default_template(weekday), Vec::new());
        }
    }

    #[test]
    fn storage_discriminants_and_wire_names_are_pinned() {
        assert_eq!(BlockKind::Deep.as_u8(), 0);
        assert_eq!(BlockKind::Reactive.as_u8(), 1);
        assert_eq!(BlockKind::Admin.as_u8(), 2);
        assert_eq!(BlockKind::from_u8(0), Some(BlockKind::Deep));
        assert_eq!(BlockKind::from_u8(1), Some(BlockKind::Reactive));
        assert_eq!(BlockKind::from_u8(2), Some(BlockKind::Admin));
        assert_eq!(BlockKind::from_u8(3), None);

        assert_eq!(Flexibility::Committed.as_u8(), 0);
        assert_eq!(Flexibility::Flexible.as_u8(), 1);
        assert_eq!(Flexibility::from_u8(0), Some(Flexibility::Committed));
        assert_eq!(Flexibility::from_u8(1), Some(Flexibility::Flexible));
        assert_eq!(Flexibility::from_u8(2), None);

        assert_eq!(
            serde_json::to_string(&BlockKind::Reactive).unwrap(),
            "\"reactive\""
        );
        assert_eq!(
            serde_json::to_string(&Flexibility::Committed).unwrap(),
            "\"committed\""
        );
        assert_eq!(
            serde_json::to_string(&ProposedAction::Swap).unwrap(),
            "\"swap\""
        );
        assert_eq!(
            serde_json::to_string(&ProposedAction::Defer).unwrap(),
            "\"defer\""
        );
        assert_eq!(
            serde_json::from_str::<ProposedAction>("\"defer\"").unwrap(),
            ProposedAction::Defer
        );
    }

    #[test]
    fn block_and_held_item_round_trip_through_json() {
        let mut b = block(date(2026, 12, 1), 540, 660);
        b.note = Some("deep work".to_owned());
        let json = serde_json::to_string(&b).unwrap();
        assert_eq!(serde_json::from_str::<Block>(&json).unwrap(), b);

        let held = HeldItem {
            id: HeldId::new(),
            task_id: TaskId::new(),
            arrived_at: ts(10),
            expires_at: ts(20),
            proposed_action: ProposedAction::Defer,
            created_at: ts(10),
        };
        let json = serde_json::to_string(&held).unwrap();
        assert_eq!(serde_json::from_str::<HeldItem>(&json).unwrap(), held);
    }

    #[test]
    fn new_ids_are_distinct_and_round_trip_through_text() {
        let a = BlockId::new();
        let b = BlockId::new();
        assert_ne!(a, b);
        assert_eq!(a.to_string().parse::<BlockId>().unwrap(), a);

        let held = HeldId::new();
        assert_eq!(held.to_string().parse::<HeldId>().unwrap(), held);
    }
}
