//! Projects, sections, and people: the organisational entities around tasks.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use ulid::{DecodeError, Ulid};

use crate::error::DomainError;
use crate::ids::next_ulid;
use crate::task::grapheme_count;
use crate::time::Timestamp;

/// Maximum number of Unicode grapheme clusters allowed in a project, section,
/// or person name.
pub const MAX_NAME_GRAPHEMES: usize = 100;

/// Trims a name and checks it is non-empty and within [`MAX_NAME_GRAPHEMES`].
///
/// # Errors
///
/// Returns [`DomainError::EmptyName`] when the trimmed name is empty and
/// [`DomainError::NameTooLong`] when it exceeds [`MAX_NAME_GRAPHEMES`].
pub fn validate_name(name: &str) -> Result<String, DomainError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(DomainError::EmptyName);
    }
    let graphemes = grapheme_count(name);
    if graphemes > MAX_NAME_GRAPHEMES {
        return Err(DomainError::NameTooLong {
            graphemes,
            max: MAX_NAME_GRAPHEMES,
        });
    }
    Ok(name.to_owned())
}

/// Trims and validates a project or section name.
///
/// Project and section names are capture tokens, so they may not contain
/// internal whitespace: `@deep work` cannot address a name with a space. Person
/// names are display-only and may contain spaces.
///
/// # Errors
///
/// Returns the errors of [`validate_name`], or
/// [`DomainError::NameContainsWhitespace`] when the trimmed name has an
/// internal whitespace character.
fn validate_token_name(name: &str) -> Result<String, DomainError> {
    let name = validate_name(name)?;
    if name.chars().any(char::is_whitespace) {
        return Err(DomainError::NameContainsWhitespace);
    }
    Ok(name)
}

macro_rules! define_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(Ulid);

        impl $name {
            /// Generates a new identifier, monotonic within this process session.
            #[must_use]
            pub fn new() -> Self {
                Self(next_ulid())
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl From<Ulid> for $name {
            fn from(ulid: Ulid) -> Self {
                Self(ulid)
            }
        }

        impl From<$name> for Ulid {
            fn from(id: $name) -> Self {
                id.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }

        impl FromStr for $name {
            type Err = DecodeError;

            fn from_str(encoded: &str) -> Result<Self, Self::Err> {
                Ulid::from_string(encoded).map(Self)
            }
        }
    };
}

define_id! {
    /// A stable, sortable identifier for a project.
    ProjectId
}

define_id! {
    /// A stable, sortable identifier for a project section.
    SectionId
}

define_id! {
    /// A stable, sortable identifier for a person.
    PersonId
}

define_id! {
    /// A stable, sortable identifier for a folder.
    FolderId
}

/// A display grouping of projects, one level deep.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    /// Stable identifier.
    pub id: FolderId,
    /// Required, trimmed display name. Spaces are allowed.
    pub name: String,
    /// Optional icon reference, `tabler:<slug>`.
    pub icon: Option<String>,
    /// Order in the sidebar, ascending.
    pub position: u32,
    /// Audit instant for creation.
    pub created_at: Timestamp,
}

impl Folder {
    /// Creates a folder at `position`.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::EmptyName`] or [`DomainError::NameTooLong`] when
    /// the name fails [`validate_name`]. Spaces are allowed.
    pub fn new(name: &str, position: u32, now: Timestamp) -> Result<Self, DomainError> {
        Ok(Self {
            id: FolderId::new(),
            name: validate_name(name)?,
            icon: None,
            position,
            created_at: now,
        })
    }

    /// Replaces the folder name.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::EmptyName`] or [`DomainError::NameTooLong`]; the
    /// current name is left unchanged.
    pub fn rename(&mut self, name: &str) -> Result<(), DomainError> {
        self.name = validate_name(name)?;
        Ok(())
    }

    /// Sets or clears the folder icon.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::InvalidIcon`] when the value is not
    /// `tabler:<slug>`.
    pub fn set_icon(&mut self, icon: Option<&str>) -> Result<(), DomainError> {
        self.icon = validate_icon(icon)?;
        Ok(())
    }
}

/// Optional metadata attached to a project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectMeta {
    /// Folder the project is filed under, if any.
    pub folder: Option<FolderId>,
    /// Optional icon reference.
    pub icon: Option<String>,
}

impl ProjectMeta {
    /// Sets or clears the folder; leaves the icon untouched.
    pub const fn set_folder(&mut self, folder: Option<FolderId>) {
        self.folder = folder;
    }

    /// Sets or clears the icon.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::InvalidIcon`] when the value is not
    /// `tabler:<slug>`.
    pub fn set_icon(&mut self, icon: Option<&str>) -> Result<(), DomainError> {
        self.icon = validate_icon(icon)?;
        Ok(())
    }
}

/// An entity that can carry an icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IconTarget {
    /// A folder.
    Folder(FolderId),
    /// A project.
    Project(ProjectId),
    /// A project section.
    Section(SectionId),
}

/// Validates a display colour: `None`, or `#RRGGBB`.
///
/// # Errors
///
/// Returns [`DomainError::InvalidColor`] when the value is malformed.
pub fn validate_color(color: Option<&str>) -> Result<Option<String>, DomainError> {
    let Some(color) = color else {
        return Ok(None);
    };
    let invalid = || DomainError::InvalidColor {
        color: color.to_owned(),
    };
    let Some(hex) = color.strip_prefix('#') else {
        return Err(invalid());
    };
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(invalid());
    }
    Ok(Some(format!("#{}", hex.to_ascii_uppercase())))
}

/// Validates an icon reference: `None`, or `tabler:` plus a lowercase slug.
///
/// # Errors
///
/// Returns [`DomainError::InvalidIcon`] when the value is not a Tabler slug.
pub fn validate_icon(icon: Option<&str>) -> Result<Option<String>, DomainError> {
    let Some(icon) = icon else {
        return Ok(None);
    };
    let invalid = || DomainError::InvalidIcon {
        icon: icon.to_owned(),
    };
    if icon.len() > 64 {
        return Err(invalid());
    }
    let Some(slug) = icon.strip_prefix("tabler:") else {
        return Err(invalid());
    };
    if slug.is_empty()
        || slug.starts_with('-')
        || slug.ends_with('-')
        || !slug
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err(invalid());
    }
    Ok(Some(icon.to_owned()))
}

/// A collection of tasks, optionally grouped into sections.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    /// Stable identifier.
    pub id: ProjectId,
    /// Required, trimmed name.
    pub name: String,
    /// Optional display colour.
    pub color: Option<String>,
    /// Set when the project is archived.
    pub archived_at: Option<Timestamp>,
    /// Audit instant for creation.
    pub created_at: Timestamp,
}

impl Project {
    /// Creates a new, unarchived project.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::EmptyName`], [`DomainError::NameTooLong`], or
    /// [`DomainError::NameContainsWhitespace`] when the name fails
    /// [`validate_token_name`].
    pub fn new(name: &str, now: Timestamp) -> Result<Self, DomainError> {
        Ok(Self {
            id: ProjectId::new(),
            name: validate_token_name(name)?,
            color: None,
            archived_at: None,
            created_at: now,
        })
    }

    /// Replaces the project name.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::EmptyName`], [`DomainError::NameTooLong`], or
    /// [`DomainError::NameContainsWhitespace`] when the name fails
    /// [`validate_token_name`]; the current name is left unchanged.
    pub fn rename(&mut self, name: &str) -> Result<(), DomainError> {
        self.name = validate_token_name(name)?;
        Ok(())
    }

    /// Sets or clears the project's display colour.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::InvalidColor`] when the value is not `#RRGGBB`.
    pub fn set_color(&mut self, color: Option<&str>) -> Result<(), DomainError> {
        self.color = validate_color(color)?;
        Ok(())
    }

    /// Archives the project. Archiving an archived project keeps the first
    /// instant.
    pub fn archive(&mut self, now: Timestamp) {
        self.archived_at.get_or_insert(now);
    }

    /// Returns whether the project has been archived.
    #[must_use]
    pub const fn is_archived(&self) -> bool {
        self.archived_at.is_some()
    }
}

/// A named ordering of tasks within a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    /// Stable identifier.
    pub id: SectionId,
    /// Project the section belongs to.
    pub project_id: ProjectId,
    /// Required, trimmed name.
    pub name: String,
    /// Order within the project, ascending.
    pub position: u32,
}

impl Section {
    /// Creates a section inside `project_id`.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::EmptyName`], [`DomainError::NameTooLong`], or
    /// [`DomainError::NameContainsWhitespace`] when the name fails
    /// [`validate_token_name`].
    pub fn new(project_id: ProjectId, name: &str, position: u32) -> Result<Self, DomainError> {
        Ok(Self {
            id: SectionId::new(),
            project_id,
            name: validate_token_name(name)?,
            position,
        })
    }

    /// Replaces the section name.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::EmptyName`], [`DomainError::NameTooLong`], or
    /// [`DomainError::NameContainsWhitespace`] when the name fails
    /// [`validate_token_name`]; the current name is left unchanged.
    pub fn rename(&mut self, name: &str) -> Result<(), DomainError> {
        self.name = validate_token_name(name)?;
        Ok(())
    }
}

/// Someone a task can be delegated to or wait on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    /// Stable identifier.
    pub id: PersonId,
    /// Required, trimmed name.
    pub name: String,
    /// Optional handle, such as `@priya`.
    pub handle: Option<String>,
    /// Optional free-form notes.
    pub notes: Option<String>,
    /// Audit instant for creation.
    pub created_at: Timestamp,
    /// Audit instant for the most recent change.
    pub updated_at: Timestamp,
}

impl Person {
    /// Creates a person record.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::EmptyName`] or [`DomainError::NameTooLong`] when
    /// the name fails [`validate_name`].
    pub fn new(name: &str, handle: Option<String>, now: Timestamp) -> Result<Self, DomainError> {
        Ok(Self {
            id: PersonId::new(),
            name: validate_name(name)?,
            handle,
            notes: None,
            created_at: now,
            updated_at: now,
        })
    }

    /// Replaces the person name and records the change at `now`.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::EmptyName`] or [`DomainError::NameTooLong`] when
    /// the name fails [`validate_name`]; the record is left unchanged.
    pub fn rename(&mut self, name: &str, now: Timestamp) -> Result<(), DomainError> {
        self.name = validate_name(name)?;
        self.updated_at = now;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::DomainError;
    use crate::time::Timestamp;

    fn ts(millis: i64) -> Timestamp {
        Timestamp::from_millisecond(millis).unwrap()
    }

    #[test]
    fn project_name_is_trimmed_and_bounded() {
        assert_eq!(Project::new("  Work  ", ts(1)).unwrap().name, "Work");
        assert!(matches!(
            Project::new("   ", ts(1)),
            Err(DomainError::EmptyName)
        ));
        assert!(Project::new(&"é".repeat(101), ts(1)).is_err());
        assert!(Project::new(&"é".repeat(100), ts(1)).is_ok());
    }

    #[test]
    fn archive_is_one_way_and_visible() {
        let mut p = Project::new("Work", ts(1)).unwrap();
        assert!(!p.is_archived());
        p.archive(ts(2));
        assert!(p.is_archived());
        assert_eq!(p.archived_at, Some(ts(2)));
        p.archive(ts(3));
        assert_eq!(p.archived_at, Some(ts(2)));
    }

    #[test]
    fn project_rename_trims_and_rejects_empty_names() {
        let mut p = Project::new("Work", ts(1)).unwrap();
        p.rename("  Work-2026 ").unwrap();
        assert_eq!(p.name, "Work-2026");
        assert!(matches!(p.rename("  "), Err(DomainError::EmptyName)));
        assert_eq!(p.name, "Work-2026");
    }

    #[test]
    fn project_and_section_names_reject_internal_whitespace() {
        assert!(matches!(
            Project::new("Deep Work", ts(1)),
            Err(DomainError::NameContainsWhitespace)
        ));
        assert!(matches!(
            Project::new("Deep\tWork", ts(1)),
            Err(DomainError::NameContainsWhitespace)
        ));
        let mut project = Project::new("Work", ts(1)).unwrap();
        assert!(matches!(
            project.rename("Work 2026"),
            Err(DomainError::NameContainsWhitespace)
        ));
        assert_eq!(project.name, "Work");

        assert!(matches!(
            Section::new(ProjectId::new(), "In Progress", 0),
            Err(DomainError::NameContainsWhitespace)
        ));
        let mut section = Section::new(ProjectId::new(), "Now", 0).unwrap();
        assert!(matches!(
            section.rename("In Progress"),
            Err(DomainError::NameContainsWhitespace)
        ));
        assert_eq!(section.name, "Now");
    }

    #[test]
    fn section_keeps_its_project_and_position() {
        let project = ProjectId::new();
        let section = Section::new(project, "  Now  ", 3).unwrap();
        assert_eq!(section.project_id, project);
        assert_eq!(section.name, "Now");
        assert_eq!(section.position, 3);
    }

    #[test]
    fn section_rename_validates_and_rejects_long_names() {
        let mut section = Section::new(ProjectId::new(), "Now", 0).unwrap();
        section.rename("  Later  ").unwrap();
        assert_eq!(section.name, "Later");
        assert!(matches!(section.rename(""), Err(DomainError::EmptyName)));
        assert!(matches!(
            section.rename(&"é".repeat(101)),
            Err(DomainError::NameTooLong { .. })
        ));
        assert_eq!(section.name, "Later");
    }

    #[test]
    fn person_records_handle_and_timestamps() {
        let p = Person::new("Priya", Some("@priya".to_owned()), ts(1)).unwrap();
        assert_eq!(p.name, "Priya");
        assert_eq!(p.handle.as_deref(), Some("@priya"));
        assert_eq!(p.notes, None);
        assert_eq!(p.created_at, ts(1));
        assert_eq!(p.updated_at, ts(1));
    }

    #[test]
    fn person_rename_updates_the_audit_instant() {
        let mut p = Person::new("Priya", None, ts(1)).unwrap();
        p.rename("  Priya Patel ", ts(2)).unwrap();
        assert_eq!(p.name, "Priya Patel");
        assert_eq!(p.created_at, ts(1));
        assert_eq!(p.updated_at, ts(2));
        assert!(matches!(p.rename(" ", ts(3)), Err(DomainError::EmptyName)));
        assert_eq!(p.name, "Priya Patel");
        assert_eq!(p.updated_at, ts(2));
    }

    #[test]
    fn person_name_is_bounded_in_graphemes() {
        assert!(Person::new(&"é".repeat(100), None, ts(1)).is_ok());
        assert!(matches!(
            Person::new(&"é".repeat(101), None, ts(1)),
            Err(DomainError::NameTooLong {
                graphemes: 101,
                max: 100
            })
        ));
    }

    #[test]
    fn folder_names_allow_spaces_and_are_bounded() {
        let folder = Folder::new("  Side Projects ", 0, ts(1)).unwrap();
        assert_eq!(folder.name, "Side Projects");
        assert_eq!(folder.icon, None);
        assert_eq!(folder.position, 0);
        assert!(matches!(
            Folder::new("   ", 0, ts(1)),
            Err(DomainError::EmptyName)
        ));
        assert!(matches!(
            Folder::new(&"é".repeat(101), 0, ts(1)),
            Err(DomainError::NameTooLong { .. })
        ));
        let mut folder = folder;
        folder.rename("Personal").unwrap();
        assert_eq!(folder.name, "Personal");
        assert!(matches!(folder.rename(""), Err(DomainError::EmptyName)));
        assert_eq!(folder.name, "Personal");
    }

    #[test]
    fn icons_are_tabler_slugs_or_absent() {
        assert_eq!(validate_icon(None).unwrap(), None);
        assert_eq!(
            validate_icon(Some("tabler:home")).unwrap().as_deref(),
            Some("tabler:home")
        );
        assert_eq!(
            validate_icon(Some("tabler:brand-github"))
                .unwrap()
                .as_deref(),
            Some("tabler:brand-github")
        );
        for bad in [
            "",
            "home",
            "tabler:",
            "tabler:Home",
            "tabler:home ",
            "tabler:-home",
            "tabler:home-",
            "lucide:home",
        ] {
            assert!(
                matches!(
                    validate_icon(Some(bad)),
                    Err(DomainError::InvalidIcon { .. })
                ),
                "{bad} should be rejected"
            );
        }
        let mut meta = ProjectMeta::default();
        meta.set_icon(Some("tabler:book")).unwrap();
        assert_eq!(meta.icon.as_deref(), Some("tabler:book"));
        meta.set_folder(Some(FolderId::new()));
        assert!(meta.folder.is_some());
        meta.set_folder(None);
        assert_eq!(meta.folder, None);
        assert_eq!(meta.icon.as_deref(), Some("tabler:book"));
    }

    #[test]
    fn ids_round_trip_through_text() {
        let id = ProjectId::new();
        let parsed: ProjectId = id.to_string().parse().unwrap();
        assert_eq!(parsed, id);
        assert_ne!(SectionId::new(), SectionId::new());
        assert_ne!(PersonId::new(), PersonId::new());
        assert_ne!(FolderId::new(), FolderId::new());
    }
}
