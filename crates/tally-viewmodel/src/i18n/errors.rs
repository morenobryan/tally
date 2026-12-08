//! Localized text for `tally_core::DomainError`.
//!
//! The English strings are the core's own `#[error(...)]` messages, repeated here as catalog keys;
//! a test keeps them identical so the two cannot drift apart.

use tally_core::{DomainError, State};

use super::{Lang, lang, t_in, tf_in};

/// The user-facing text of `error` in the active language.
pub fn localized_error(error: &DomainError) -> String {
    localized_error_in(lang(), error)
}

/// The user-facing text of `error` in `language`.
#[expect(
    clippy::too_many_lines,
    reason = "one flat arm per DomainError variant keeps the match exhaustive and easy to audit"
)]
pub fn localized_error_in(language: Lang, error: &DomainError) -> String {
    match error {
        DomainError::EmptyTitle => t_in(language, "Add a title, then try again.").to_owned(),
        DomainError::TitleTooLong { graphemes, max } => tf_in(
            language,
            "Too long: {} characters, limit {}. Shorten it and press return.",
            &[graphemes, max],
        ),
        DomainError::NotesTooLong { graphemes, max } => tf_in(
            language,
            "Notes are too long: {} characters, limit {}. Shorten them and try again.",
            &[graphemes, max],
        ),
        DomainError::EmptyName => t_in(language, "Add a name, then try again.").to_owned(),
        DomainError::NameTooLong { graphemes, max } => tf_in(
            language,
            "That name is too long: {} characters, limit {}. Shorten it and try again.",
            &[graphemes, max],
        ),
        DomainError::InvalidColor { color } => {
            tf_in(language, "\"{}\" is not a valid colour. Use a #RRGGBB value such as #3366CC.", &[color])
        }
        DomainError::InvalidIcon { icon } => {
            tf_in(language, "\"{}\" is not a valid icon. Use the form tabler:<slug>, for example tabler:star.", &[icon])
        }
        DomainError::InvalidTransition { action, state } => tf_in(
            language,
            "Cannot {} a task in the {} state. Choose another task or action.",
            &[
                &action_word(language, action),
                &state_word(language, *state),
            ],
        ),
        DomainError::AlreadyWaiting => {
            t_in(language, "That task is already waiting on someone. Pick another task.").to_owned()
        }
        DomainError::NotWaiting => t_in(language, "That task is not waiting. Pick a task that is waiting.").to_owned(),
        DomainError::ChaseInPast { chase_on } => {
            tf_in(language, "The chase date {} is before today. Pick today or a later date.", &[chase_on])
        }
        DomainError::DueAfterDeadline {
            due_on,
            deadline_on,
        } => tf_in(
            language,
            "The due date {} is after the hard due date {}. Pick an earlier due date or move the hard due date.",
            &[due_on, deadline_on],
        ),
        DomainError::SnoozeStarted => t_in(
            language,
            "A started task cannot be snoozed. Complete or drop it first.",
        )
        .to_owned(),
        DomainError::NotSnoozed => t_in(language, "That task is not snoozed. Pick a snoozed task.").to_owned(),
        DomainError::SnoozeWaiting => t_in(
            language,
            "Waiting tasks keep their chase date. Change the chase date instead.",
        )
        .to_owned(),
        DomainError::SnoozeNotInFuture { until } => {
            tf_in(language, "The snooze time {} has already passed. Pick a later time.", &[until])
        }
        DomainError::SnoozeSchedule => {
            t_in(language, "Could not work out tomorrow's snooze time. Try again, or pick a date yourself.").to_owned()
        }
        DomainError::WipCapOutOfRange { value } => {
            tf_in(language, "A WIP cap of {} is out of range. Choose a number from 1 to 32.", &[value])
        }
        DomainError::InvalidBlockTime => t_in(
            language,
            "A block must start before it ends and finish by midnight. Adjust its times.",
        )
        .to_owned(),
        DomainError::BlocksOverlap => {
            t_in(language, "Blocks on the same day cannot overlap. Move or shorten one.").to_owned()
        }
        DomainError::EmptyTemplate => {
            t_in(language, "Add a block to this day before saving it as a template.").to_owned()
        }
        DomainError::SectionRequiresProject => {
            t_in(language, "A section needs a project. Pick a project first.").to_owned()
        }
        DomainError::SectionProjectMismatch => {
            t_in(language, "That section belongs to another project. Pick one from this project.").to_owned()
        }
        DomainError::ProjectNotFound(id) => tf_in(language, "no project with id {}", &[id]),
        DomainError::FolderNotFound(id) => tf_in(language, "no folder with id {}", &[id]),
        DomainError::SectionNotFound(id) => tf_in(language, "no section with id {}", &[id]),
        DomainError::PersonNotFound(id) => tf_in(language, "no person with id {}", &[id]),
        DomainError::BlockNotFound(id) => tf_in(language, "no block with id {}", &[id]),
        DomainError::BlockNotEmpty => {
            t_in(language, "This block has planned tasks. Unplan them, then delete the block.").to_owned()
        }
        DomainError::BlockTooSmall => t_in(
            language,
            "This block is too small for the work planned in it. Unplan a task or keep the block longer.",
        )
        .to_owned(),
        DomainError::BlockKindMismatch => t_in(
            language,
            "This block's kind would exclude work already planned in it. Unplan that work or keep the kind.",
        )
        .to_owned(),
        DomainError::HeldFull => t_in(language, "The held lane is full. Clear an item first.").to_owned(),
        DomainError::HeldNotFound(id) => tf_in(language, "no held item with id {}", &[id]),
        DomainError::NotUrgent => {
            t_in(language, "Only unplanned, unfinished tasks can be held. Pick another task.").to_owned()
        }
        DomainError::PlanStale => {
            t_in(language, "The day plan changed. Recompute the proposal.").to_owned()
        }
        DomainError::NoRoom => t_in(
            language,
            "No block has room for this task. Make a block longer or add one.",
        )
        .to_owned(),
        DomainError::BlockFull => t_in(
            language,
            "That block has no room for this task. Pick another block or make it longer.",
        )
        .to_owned(),
        DomainError::BlockWrongKind => t_in(
            language,
            "That block is committed to another kind of work. Pick another block or make it flexible.",
        )
        .to_owned(),
        DomainError::RecurringNeedsDue => {
            t_in(language, "A repeating task needs a due date. Clear Repeat first.").to_owned()
        }
        DomainError::PreferredBlockWrongKind => {
            t_in(language, "That block is committed to another kind of work.").to_owned()
        }
        DomainError::NotPlaceable => t_in(
            language,
            "Only active tasks that are not held can be placed. Pick another task.",
        )
        .to_owned(),
        DomainError::PlacePastDay => {
            t_in(language, "Past days are read-only. Nothing was changed.").to_owned()
        }
        DomainError::ArchivedProject => t_in(language, "That project is archived. Restore it first.").to_owned(),
        DomainError::DuplicateName { entity } => tf_in(
            language,
            "A {} with that name already exists. Pick another name.",
            &[&entity_word(language, entity)],
        ),
        DomainError::ProjectNameTaken { name } => tf_in(
            language,
            "Another project is named {}. Rename it, then undo again.",
            &[name],
        ),
        DomainError::PersonNameTaken { name } => tf_in(
            language,
            "Another person is named {}. Rename them, then undo again.",
            &[name],
        ),
        DomainError::SectionNameTaken { name } => tf_in(
            language,
            "Another section in this project is named {}. Rename it, then undo again.",
            &[name],
        ),
        DomainError::PersonHasWaiting { name, count: 1 } => tf_in(
            language,
            "{} has 1 waiting task. Reassign it first.",
            &[name],
        ),
        DomainError::PersonHasWaiting { name, count } => tf_in(
            language,
            "{} has {} waiting tasks. Reassign them first.",
            &[name, count],
        ),
        DomainError::WipLimit { cap, started } => tf_in(
            language,
            "You already have {} started and the cap is {}. Finish or drop one first.",
            &[started, cap],
        ),
        DomainError::NotFound(id) => tf_in(language, "no task with id {}", &[id]),
        DomainError::NothingToUndo => t_in(language, "There is nothing to undo.").to_owned(),
        DomainError::NothingToRedo => t_in(language, "There is nothing to redo.").to_owned(),
        DomainError::Persistence(source) => tf_in(
            language,
            "Could not save the change: {}. Try again.",
            &[source],
        ),
    }
}

/// The verb in `InvalidTransition`, which the core supplies as a bare English word.
///
/// These words are matched here, not catalogued, so they cannot collide with UI strings of the
/// same spelling that are translated differently.
fn action_word(language: Lang, action: &'static str) -> &'static str {
    match (language, action) {
        (Lang::PtBr, "accept") => "aceitar",
        (Lang::PtBr, "complete") => "concluir",
        (Lang::PtBr, "delegate") => "delegar",
        (Lang::PtBr, "drop") => "descartar",
        (Lang::PtBr, "start") => "iniciar",
        _ => action,
    }
}

/// The entity noun in `DuplicateName`, supplied by the core as a bare English word.
fn entity_word(language: Lang, entity: &'static str) -> &'static str {
    match (language, entity) {
        (Lang::PtBr, "folder") => "uma pasta",
        (Lang::PtBr, "person") => "uma pessoa",
        (Lang::PtBr, "project") => "um projeto",
        (Lang::PtBr, "section") => "uma seção",
        _ => entity,
    }
}

/// A task state as the core's `{state:?}` renders it.
const fn state_word(language: Lang, state: State) -> &'static str {
    match (language, state) {
        (Lang::En, State::Inbox) => "Inbox",
        (Lang::En, State::Active) => "Active",
        (Lang::En, State::Waiting) => "Waiting",
        (Lang::En, State::Done) => "Done",
        (Lang::En, State::Dropped) => "Dropped",
        (Lang::PtBr, State::Inbox) => "Entrada",
        (Lang::PtBr, State::Active) => "Ativa",
        (Lang::PtBr, State::Waiting) => "Aguardando",
        (Lang::PtBr, State::Done) => "Concluída",
        (Lang::PtBr, State::Dropped) => "Descartada",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::{Timestamp, civil::date};
    use tally_core::{
        BlockId, FolderId, HeldId, PersonId, ProjectId, SectionId, SinkError, TaskId,
    };

    fn every_variant() -> Vec<DomainError> {
        let date = date(2027, 3, 4);
        vec![
            DomainError::EmptyTitle,
            DomainError::TitleTooLong {
                graphemes: 501,
                max: 500,
            },
            DomainError::NotesTooLong {
                graphemes: 20_001,
                max: 20_000,
            },
            DomainError::EmptyName,
            DomainError::NameTooLong {
                graphemes: 81,
                max: 80,
            },
            DomainError::InvalidColor {
                color: "red".to_owned(),
            },
            DomainError::InvalidIcon {
                icon: "star".to_owned(),
            },
            DomainError::InvalidTransition {
                action: "complete",
                state: State::Dropped,
            },
            DomainError::AlreadyWaiting,
            DomainError::NotWaiting,
            DomainError::ChaseInPast { chase_on: date },
            DomainError::DueAfterDeadline {
                due_on: date,
                deadline_on: date,
            },
            DomainError::SnoozeStarted,
            DomainError::SnoozeWaiting,
            DomainError::NotSnoozed,
            DomainError::SnoozeNotInFuture {
                until: Timestamp::from_second(1_000).unwrap(),
            },
            DomainError::SnoozeSchedule,
            DomainError::WipCapOutOfRange { value: 40 },
            DomainError::InvalidBlockTime,
            DomainError::BlocksOverlap,
            DomainError::EmptyTemplate,
            DomainError::SectionRequiresProject,
            DomainError::SectionProjectMismatch,
            DomainError::ProjectNotFound(ProjectId::new()),
            DomainError::FolderNotFound(FolderId::new()),
            DomainError::SectionNotFound(SectionId::new()),
            DomainError::PersonNotFound(PersonId::new()),
            DomainError::BlockNotFound(BlockId::new()),
            DomainError::BlockNotEmpty,
            DomainError::BlockTooSmall,
            DomainError::BlockKindMismatch,
            DomainError::HeldFull,
            DomainError::HeldNotFound(HeldId::new()),
            DomainError::NotUrgent,
            DomainError::PlanStale,
            DomainError::NoRoom,
            DomainError::BlockFull,
            DomainError::BlockWrongKind,
            DomainError::RecurringNeedsDue,
            DomainError::PreferredBlockWrongKind,
            DomainError::NotPlaceable,
            DomainError::PlacePastDay,
            DomainError::ArchivedProject,
            DomainError::DuplicateName { entity: "project" },
            DomainError::ProjectNameTaken {
                name: "Work".to_owned(),
            },
            DomainError::PersonNameTaken {
                name: "Priya".to_owned(),
            },
            DomainError::SectionNameTaken {
                name: "Ops".to_owned(),
            },
            DomainError::PersonHasWaiting {
                name: "Priya".to_owned(),
                count: 1,
            },
            DomainError::PersonHasWaiting {
                name: "Priya".to_owned(),
                count: 2,
            },
            DomainError::WipLimit { cap: 3, started: 3 },
            DomainError::NotFound(TaskId::new()),
            DomainError::NothingToUndo,
            DomainError::NothingToRedo,
            DomainError::Persistence(SinkError::Backend("disk full".to_owned())),
        ]
    }

    #[test]
    fn every_domain_error_has_english_text_matching_core() {
        for error in every_variant() {
            assert_eq!(
                localized_error_in(Lang::En, &error),
                error.to_string(),
                "{error:?}"
            );
            assert_eq!(localized_error(&error), error.to_string(), "{error:?}");
        }
    }

    #[test]
    fn every_action_entity_and_state_word_matches_core_in_english() {
        for (action, state) in [
            ("accept", State::Inbox),
            ("complete", State::Active),
            ("delegate", State::Waiting),
            ("drop", State::Done),
            ("start", State::Dropped),
        ] {
            let error = DomainError::InvalidTransition { action, state };
            assert_eq!(localized_error_in(Lang::En, &error), error.to_string());
            let pt = localized_error_in(Lang::PtBr, &error);
            assert!(!pt.contains(action), "{pt}");
        }
        for entity in ["folder", "person", "project", "section"] {
            let error = DomainError::DuplicateName { entity };
            let pt = localized_error_in(Lang::PtBr, &error);
            assert!(!pt.contains(entity), "{pt}");
        }
    }

    #[test]
    fn domain_errors_translate_in_pt_br() {
        let empty = localized_error_in(Lang::PtBr, &DomainError::EmptyTitle);
        assert_ne!(empty, "");
        assert_ne!(empty, DomainError::EmptyTitle.to_string());
        let long = localized_error_in(
            Lang::PtBr,
            &DomainError::TitleTooLong {
                graphemes: 501,
                max: 500,
            },
        );
        assert!(long.contains("501") && long.contains("500"), "{long}");
        for error in every_variant() {
            let pt = localized_error_in(Lang::PtBr, &error);
            assert_ne!(pt, error.to_string(), "untranslated: {error:?}");
            assert!(!pt.contains("{}"), "{pt}");
        }
    }

    #[test]
    fn too_long_messages_are_plain_sentences_with_a_next_step() {
        let long = DomainError::TitleTooLong {
            graphemes: 612,
            max: 500,
        };
        assert_eq!(
            localized_error_in(Lang::En, &long),
            "Too long: 612 characters, limit 500. Shorten it and press return."
        );
        for error in every_variant() {
            for language in [Lang::En, Lang::PtBr] {
                assert!(
                    !localized_error_in(language, &error).contains("grapheme"),
                    "{error:?}"
                );
            }
        }
        // Every message the UI can show is a sentence with a next step. Left alone on purpose:
        // the "no ... with id" lookups, which the UI cannot reach (it only offers rows that exist).
        for error in every_variant() {
            if localized_error_in(Lang::En, &error).starts_with("no ") {
                continue;
            }
            for language in [Lang::En, Lang::PtBr] {
                let text = localized_error_in(language, &error);
                assert!(!text.chars().next().unwrap().is_lowercase(), "{text}");
                assert!(text.ends_with('.'), "needs a full stop: {text}");
            }
        }
    }
}
