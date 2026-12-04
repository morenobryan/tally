//! Overview logic moved out of the GPUI view code (wave 3).
//!
//! `handle_overview` split so the window applies the navigation, the repeat
//! gate of `on_overview_key` in `crates/tally-app/src/ui/task_list.rs`, and
//! the week summary `crates/tally-app/src/ui/overview.rs` formats.
//!
//! Navigation stays with the window: [`Shell::overview_key`] returns an
//! [`OverviewAction`] and the window applies it with
//! [`Shell::show_focus_for`] or [`Shell::show_list`].
//! [`Shell::handle_overview`] is the same in one call, kept for the GPUI app.

use tally_core::ProjectId;

use crate::i18n::{Lang, lang, tf_in};
use crate::shell::Shell;
use crate::view_model::{OverviewKey, WeekSummary};

/// What the window must do after an overview key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverviewAction {
    /// The selection moved (or stayed clamped); repaint.
    Moved,
    /// Show Focus for this project.
    OpenFocus(ProjectId),
    /// Return to the list.
    Leave,
    /// Nothing to do: ↵ on an empty table.
    Nothing,
}

impl Shell {
    /// Applies one overview key without leaving the screen.
    ///
    /// Returns `None` for an auto-repeat of ↵ or esc (only j/k/↑/↓ repeat).
    pub fn overview_key(&mut self, key: OverviewKey, repeat: bool) -> Option<OverviewAction> {
        if repeat && !key.accepts_repeat() {
            return None;
        }
        Some(match key {
            OverviewKey::Next => {
                self.overview.move_selection(1);
                OverviewAction::Moved
            }
            OverviewKey::Prev => {
                self.overview.move_selection(-1);
                OverviewAction::Moved
            }
            OverviewKey::Open => self
                .overview
                .selected_project()
                .map_or(OverviewAction::Nothing, OverviewAction::OpenFocus),
            OverviewKey::Escape => OverviewAction::Leave,
        })
    }

    /// "{c} min committed · {f} min flexible · {n} block(s)" in the app
    /// language (pt-BR treats 0 blocks as singular).
    pub fn overview_week_summary(&self) -> String {
        week_summary_in(lang(), &self.overview.week)
    }
}

fn week_summary_in(language: Lang, week: &WeekSummary) -> String {
    let args: &[&dyn std::fmt::Display] =
        &[&week.committed_min, &week.flexible_min, &week.block_count];
    let count = week.block_count;
    if count == 1 || (language == Lang::PtBr && count == 0) {
        tf_in(
            language,
            "{} min committed · {} min flexible · {} block",
            args,
        )
    } else {
        tf_in(
            language,
            "{} min committed · {} min flexible · {} blocks",
            args,
        )
    }
}

#[cfg(test)]
mod tests {
    use crate::i18n::{Lang, tf_in};
    use crate::screens::focus::tests::shell_with_projects;
    use crate::shell::AppMode;
    use crate::view_model::{OverviewKey, WeekSummary};

    use super::{OverviewAction, week_summary_in};

    #[test]
    fn overview_enter_asks_for_focus_on_the_selected_project() {
        let (mut shell, ids, _dir) = shell_with_projects(&["Beta", "alpha"]);
        shell.show_overview();
        assert_eq!(shell.mode, AppMode::Overview);
        // Rows sort by case-folded name: alpha, Beta.
        assert_eq!(shell.overview.selected_project(), Some(ids[1]));
        assert_eq!(
            shell.overview_key(OverviewKey::Next, true),
            Some(OverviewAction::Moved)
        );
        assert_eq!(
            shell.overview_key(OverviewKey::Next, false),
            Some(OverviewAction::Moved)
        );
        assert_eq!(shell.overview.selected_project(), Some(ids[0]), "clamped");
        assert_eq!(shell.overview_key(OverviewKey::Open, true), None);
        let Some(OverviewAction::OpenFocus(project)) = shell.overview_key(OverviewKey::Open, false)
        else {
            panic!("↵ opens focus");
        };
        assert_eq!(shell.mode, AppMode::Overview, "the window navigates");
        shell.show_focus_for(Some(project));
        assert_eq!(shell.mode, AppMode::Focus);
        assert_eq!(shell.focus.project_name.as_deref(), Some("Beta"));

        shell.show_overview();
        assert_eq!(shell.overview_key(OverviewKey::Escape, true), None);
        assert_eq!(
            shell.overview_key(OverviewKey::Escape, false),
            Some(OverviewAction::Leave)
        );
    }

    #[test]
    fn overview_enter_on_an_empty_table_does_nothing() {
        let (mut shell, _ids, _dir) = shell_with_projects(&[]);
        shell.show_overview();
        assert_eq!(
            shell.overview_key(OverviewKey::Open, false),
            Some(OverviewAction::Nothing)
        );
    }

    #[test]
    fn week_summary_follows_the_plural_rule_of_each_language() {
        let week = |block_count| WeekSummary {
            committed_min: 90,
            flexible_min: 30,
            block_count,
        };
        assert_eq!(
            week_summary_in(Lang::En, &week(1)),
            "90 min committed · 30 min flexible · 1 block"
        );
        assert_eq!(
            week_summary_in(Lang::En, &week(0)),
            "90 min committed · 30 min flexible · 0 blocks"
        );
        let singular = |n: u32| {
            tf_in(
                Lang::PtBr,
                "{} min committed · {} min flexible · {} block",
                &[&90, &30, &n],
            )
        };
        let plural = |n: u32| {
            tf_in(
                Lang::PtBr,
                "{} min committed · {} min flexible · {} blocks",
                &[&90, &30, &n],
            )
        };
        assert_eq!(week_summary_in(Lang::PtBr, &week(0)), singular(0));
        assert_eq!(week_summary_in(Lang::PtBr, &week(1)), singular(1));
        assert_eq!(week_summary_in(Lang::PtBr, &week(2)), plural(2));
        assert_ne!(singular(2), plural(2), "the catalog has both forms");
    }
}
