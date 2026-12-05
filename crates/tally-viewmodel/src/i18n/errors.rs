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
        DomainError::EmptyTitle => t_in(language, "a task title is required").to_owned(),
        DomainError::TitleTooLong { graphemes, max } => tf_in(
            language,
            "title is {} graphemes; the maximum is {}",
            &[graphemes, max],
        ),
        DomainError::NotesTooLong { graphemes, max } => tf_in(
            language,
            "notes are {} graphemes; the maximum is {}",
            &[graphemes, max],
        ),
        DomainError::EmptyName => t_in(language, "a name is required").to_owned(),
        DomainError::NameTooLong { graphemes, max } => tf_in(
            language,
            "name is {} graphemes; the maximum is {}",
            &[graphemes, max],
        ),
        DomainError::NameContainsWhitespace => {
            t_in(language, "project and section names cannot contain spaces").to_owned()
        }
        DomainError::InvalidColor { color } => {
            tf_in(language, "\"{}\" is not a #RRGGBB colour", &[color])
        }
        DomainError::InvalidIcon { icon } => {
            tf_in(language, "\"{}\" is not a tabler:<slug> icon", &[icon])
        }
        DomainError::InvalidTransition { action, state } => tf_in(
            language,
            "cannot {} a task in the {} state",
            &[
                &action_word(language, action),
                &state_word(language, *state),
            ],
        ),
        DomainError::AlreadyWaiting => {
            t_in(language, "that task is already waiting on someone").to_owned()
        }
        DomainError::NotWaiting => t_in(language, "that task is not waiting").to_owned(),
        DomainError::ChaseInPast { chase_on } => {
            tf_in(language, "chase date {} is before today", &[chase_on])
        }
        DomainError::DueAfterDeadline {
            due_on,
            deadline_on,
        } => tf_in(
            language,
            "due date {} is after the deadline {}",
            &[due_on, deadline_on],
        ),
        DomainError::SnoozeStarted => t_in(
            language,
            "cannot snooze a started task: complete or drop it first",
        )
        .to_owned(),
        DomainError::NotSnoozed => t_in(language, "the task is not snoozed").to_owned(),
        DomainError::SnoozeWaiting => {
            t_in(language, "waiting tasks keep their chase date").to_owned()
        }
        DomainError::SnoozeNotInFuture { until } => {
            tf_in(language, "snooze time {} is not in the future", &[until])
        }
        DomainError::SnoozeSchedule => {
            t_in(language, "could not work out tomorrow's local snooze time").to_owned()
        }
        DomainError::WipCapOutOfRange { value } => {
            tf_in(language, "WIP cap {} is outside 1..=32", &[value])
        }
        DomainError::InvalidBlockTime => t_in(
            language,
            "a block must start before it ends and end by the end of the day",
        )
        .to_owned(),
        DomainError::BlocksOverlap => {
            t_in(language, "blocks on the same date cannot overlap").to_owned()
        }
        DomainError::SectionRequiresProject => {
            t_in(language, "a section requires a project").to_owned()
        }
        DomainError::SectionProjectMismatch => {
            t_in(language, "that section belongs to another project").to_owned()
        }
        DomainError::ProjectNotFound(id) => tf_in(language, "no project with id {}", &[id]),
        DomainError::FolderNotFound(id) => tf_in(language, "no folder with id {}", &[id]),
        DomainError::SectionNotFound(id) => tf_in(language, "no section with id {}", &[id]),
        DomainError::PersonNotFound(id) => tf_in(language, "no person with id {}", &[id]),
        DomainError::BlockNotFound(id) => tf_in(language, "no block with id {}", &[id]),
        DomainError::BlockNotEmpty => {
            t_in(language, "a block with planned tasks cannot be deleted").to_owned()
        }
        DomainError::BlockTooSmall => t_in(
            language,
            "a block cannot be shrunk below the work already planned into it",
        )
        .to_owned(),
        DomainError::BlockKindMismatch => t_in(
            language,
            "a block's kind cannot exclude work already planned into it",
        )
        .to_owned(),
        DomainError::HeldFull => t_in(language, "the held lane is full").to_owned(),
        DomainError::HeldNotFound(id) => tf_in(language, "no held item with id {}", &[id]),
        DomainError::NotUrgent => {
            t_in(language, "only unplanned, unfinished tasks can be held").to_owned()
        }
        DomainError::PlanStale => {
            t_in(language, "the day plan changed; recompute the proposal").to_owned()
        }
        DomainError::ArchivedProject => t_in(language, "that project is archived").to_owned(),
        DomainError::DuplicateName { entity } => tf_in(
            language,
            "a {} with that name already exists",
            &[&entity_word(language, entity)],
        ),
        DomainError::WipLimit { cap, started } => tf_in(
            language,
            "cannot start another task: {} already started, cap is {}",
            &[started, cap],
        ),
        DomainError::NotFound(id) => tf_in(language, "no task with id {}", &[id]),
        DomainError::NothingToUndo => t_in(language, "there is nothing to undo").to_owned(),
        DomainError::NothingToRedo => t_in(language, "there is nothing to redo").to_owned(),
        DomainError::Persistence(source) => {
            tf_in(language, "could not persist the change: {}", &[source])
        }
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
            DomainError::NameContainsWhitespace,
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
            DomainError::ArchivedProject,
            DomainError::DuplicateName { entity: "project" },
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
}
