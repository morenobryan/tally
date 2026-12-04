//! Waiting logic moved out of the former Rust UI code (wave 3).
//!
//! This is the chase-date
//! comparison `waiting_row` made while drawing
//! (the former Rust UI's `waiting.rs`) and the header's due count.
//!
//! Keys stay [`Shell::handle_waiting`] (Escape returns to the list; a resume
//! or push rebuilds the list and sidebar), entering stays
//! [`Shell::show_waiting`].

use tally_core::LocalDate;

use crate::shell::Shell;

/// How a waiting row's chase date compares with today.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitingChase {
    /// A legacy row without a chase date: "no chase date".
    None,
    /// Chased before today: "chase {} · overdue", in the danger colour.
    Overdue(LocalDate),
    /// Chased today: "chase today".
    Today,
    /// Chased later: "chase {}".
    Upcoming(LocalDate),
}

impl WaitingChase {
    /// Compares `chase_on` with `today`.
    pub fn of(chase_on: Option<LocalDate>, today: LocalDate) -> Self {
        chase_on.map_or(Self::None, |chase_on| match chase_on.cmp(&today) {
            std::cmp::Ordering::Less => Self::Overdue(chase_on),
            std::cmp::Ordering::Equal => Self::Today,
            std::cmp::Ordering::Greater => Self::Upcoming(chase_on),
        })
    }
}

impl Shell {
    /// The chase state of every Waiting row, in display order, against the
    /// controller's today.
    pub fn waiting_chases(&self) -> Vec<WaitingChase> {
        let today = self.today();
        self.waiting
            .rows
            .iter()
            .map(|row| WaitingChase::of(row.chase_on, today))
            .collect()
    }

    /// Rows due for a chase (today or earlier), for the header's
    /// "{} waiting · {} due".
    pub fn waiting_due_count(&self) -> u32 {
        u32::try_from(self.waiting.rows.iter().filter(|row| row.due).count()).unwrap_or(u32::MAX)
    }
}

#[cfg(test)]
#[path = "waiting_tests.rs"]
mod tests;
