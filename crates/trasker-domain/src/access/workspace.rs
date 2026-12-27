use std::fmt;

use thiserror::Error;

use super::{FormatError, check_format};
use crate::{
    Changed, WorkspaceId,
    events::{EventData, Replaced, WorkspaceUpdated},
};

/// The name of a workspace, in its store or in the files on a computer. The two
/// can differ.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct WorkspaceName(String);

impl WorkspaceName {
    /// Accepts a name in the correct format.
    ///
    /// # Errors
    ///
    /// Gives the first rule that the text breaks.
    pub fn new(text: impl Into<String>) -> Result<Self, FormatError> {
        let text = text.into();

        check_format(&text)?;

        Ok(Self(text))
    }

    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for WorkspaceName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// The full contents of one store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    id: WorkspaceId,
    name: WorkspaceName,
}

impl Workspace {
    /// Makes the workspace of a store. `existing` is the one that the store
    /// already has.
    ///
    /// # Errors
    ///
    /// A store has exactly one workspace, so it refuses a second one.
    pub fn initialize(
        id: WorkspaceId,
        name: WorkspaceName,
        existing: Option<&Self>,
    ) -> Result<Changed<Self>, AlreadyInitialized> {
        if existing.is_some() {
            return Err(AlreadyInitialized);
        }

        let workspace = Self::from_stored(id, name);

        Ok(Changed::new(
            workspace.clone(),
            EventData::WorkspaceInitialized(workspace),
        ))
    }

    /// Gives the workspace a new name. No file of the workspace follows it.
    #[must_use]
    pub fn update(&self, name: WorkspaceName) -> Changed<Self> {
        if name == self.name {
            return Changed::existing(self.clone(), []);
        }

        let event = WorkspaceUpdated {
            workspace: self.id,
            name: Replaced {
                old: self.name.clone(),
                new: name.clone(),
            },
        };

        Changed::existing(
            Self::from_stored(self.id, name),
            [EventData::WorkspaceUpdated(event)],
        )
    }

    /// Builds a workspace that a store already contains.
    #[must_use]
    pub fn from_stored(id: WorkspaceId, name: WorkspaceName) -> Self {
        Self { id, name }
    }

    /// The permanent identifier.
    #[must_use]
    pub fn id(&self) -> WorkspaceId {
        self.id
    }

    /// The name, which is only for display.
    #[must_use]
    pub fn name(&self) -> &WorkspaceName {
        &self.name
    }
}

/// The store already has a workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("the store already has a workspace")]
pub struct AlreadyInitialized;

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    #[test]
    fn a_new_name_has_an_event_and_the_same_name_has_none() {
        let name = |text| WorkspaceName::new(text).unwrap();
        let id = WorkspaceId::new(Uuid::from_u128(1));
        let personal = Workspace::from_stored(id, name("personal"));
        let changed = personal.update(name("work"));

        assert!(!changed.is_new());
        assert_eq!(changed.object(), &Workspace::from_stored(id, name("work")));
        assert_eq!(
            changed.events(),
            [EventData::WorkspaceUpdated(WorkspaceUpdated {
                workspace: id,
                name: Replaced {
                    old: name("personal"),
                    new: name("work"),
                },
            })]
        );

        let same = personal.update(name("personal"));

        assert_eq!(same.object(), &personal);
        assert_eq!(same.events(), []);
    }

    #[test]
    fn a_name_obeys_the_format() {
        for text in ["personal", "a", "work-2", &"a".repeat(32)] {
            assert!(WorkspaceName::new(text).is_ok(), "{text}");
        }

        for text in [
            "",
            "Personal",
            "2work",
            "my work",
            "a--b",
            "../etc",
            "a/b",
            &"a".repeat(33),
        ] {
            assert!(WorkspaceName::new(text).is_err(), "{text}");
        }
    }
}
