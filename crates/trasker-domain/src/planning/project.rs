use thiserror::Error;

use crate::{
    Changed, Edit, LongText, Name, ProjectId, Timestamp,
    edit::replace,
    events::{EventData, ProjectStatusChanged, ProjectUpdated, Replaced},
};

/// A collection of work for one outcome. Its tasks can be in many lanes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project(StoredProject);

/// The values of a project, for code that loads one.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Project` describe the values")]
pub struct StoredProject {
    pub id: ProjectId,
    pub name: Name,
    pub description: Option<LongText>,
    pub status: ProjectStatus,
    pub target_at: Option<Timestamp>,
    pub is_archived: bool,
}

/// The values of a project that does not exist yet.
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the methods of `Project` describe the values")]
pub struct NewProject {
    pub id: ProjectId,
    pub name: Name,
    pub description: Option<LongText>,
    pub target_at: Option<Timestamp>,
}

/// The new values of a project. It keeps each value that is `None` or `Keep`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Project` describe the values")]
pub struct ProjectUpdate {
    pub name: Option<Name>,
    pub description: Edit<LongText>,
    pub target_at: Edit<Timestamp>,
}

/// The step in the life of a project. No one can add a different one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectStatus {
    /// No one works on it yet.
    Planned,
    /// The work is in progress.
    Active,
    /// The outcome exists.
    Done,
    /// No one will make the outcome.
    Canceled,
}

/// A different project has the name. The caller perhaps cannot see that
/// project, so the text does not name one.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("the project name {0} is not available, so select another one")]
pub struct ProjectNameTaken(pub Name);

/// New work cannot use an archived project.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("the project {0} is archived")]
pub struct ProjectArchived(pub Name);

impl Project {
    /// Makes a project, which starts as `Planned`. `projects` has all projects
    /// of the workspace.
    ///
    /// # Errors
    ///
    /// Refuses the name of a different project.
    pub fn create(new: NewProject, projects: &[Self]) -> Result<Changed<Self>, ProjectNameTaken> {
        let NewProject {
            id,
            name,
            description,
            target_at,
        } = new;
        let project = Self(StoredProject {
            id,
            name,
            description,
            status: ProjectStatus::Planned,
            target_at,
            is_archived: false,
        });

        project.check_name(projects)?;

        Ok(Changed::new(
            project.clone(),
            EventData::ProjectCreated(project),
        ))
    }

    /// Changes the values of the project, also of an archived one. `projects`
    /// has all projects of the workspace.
    ///
    /// # Errors
    ///
    /// Refuses the name of a different project.
    pub fn update(
        &self,
        update: ProjectUpdate,
        projects: &[Self],
    ) -> Result<Changed<Self>, ProjectNameTaken> {
        let ProjectUpdate {
            name,
            description,
            target_at,
        } = update;
        let mut project = self.clone();
        let values = &mut project.0;
        let event = ProjectUpdated {
            project: values.id,
            name: name.and_then(|name| replace(&mut values.name, name)),
            description: description.apply(&mut values.description),
            target_at: target_at.apply(&mut values.target_at),
        };

        if project == *self {
            return Ok(Changed::existing(project, []));
        }

        project.check_name(projects)?;

        Ok(Changed::existing(
            project,
            [EventData::ProjectUpdated(event)],
        ))
    }

    /// Moves the project to a status. Each move is permitted, so that a person
    /// can correct a mistake or start the work again.
    #[must_use]
    pub fn set_status(&self, status: ProjectStatus) -> Changed<Self> {
        if self.status() == status {
            return Changed::existing(self.clone(), []);
        }

        let project = Self(StoredProject {
            status,
            ..self.0.clone()
        });
        let event = ProjectStatusChanged {
            project: self.id(),
            status: Replaced {
                old: self.status(),
                new: status,
            },
        };

        Changed::existing(project, [EventData::ProjectStatusChanged(event)])
    }

    /// Stops new work for the project. It keeps its name.
    #[must_use]
    pub fn archive(&self) -> Changed<Self> {
        self.with_archived(true, EventData::ProjectArchived)
    }

    /// Permits new work for the project again.
    #[must_use]
    pub fn restore(&self) -> Changed<Self> {
        self.with_archived(false, EventData::ProjectRestored)
    }

    fn with_archived(
        &self,
        is_archived: bool,
        event: impl FnOnce(ProjectId) -> EventData,
    ) -> Changed<Self> {
        if self.is_archived() == is_archived {
            return Changed::existing(self.clone(), []);
        }

        let project = Self(StoredProject {
            is_archived,
            ..self.0.clone()
        });

        Changed::existing(project, [event(self.id())])
    }

    /// Checks that a task can come into the project.
    pub(crate) fn check_new_task(&self) -> Result<(), ProjectArchived> {
        if self.is_archived() {
            return Err(ProjectArchived(self.name().clone()));
        }

        Ok(())
    }

    /// An archived project keeps its name, so that a restore always operates.
    fn check_name(&self, projects: &[Self]) -> Result<(), ProjectNameTaken> {
        let is_taken = projects
            .iter()
            .any(|other| other.id() != self.id() && other.name().is_same_name(self.name()));

        if is_taken {
            return Err(ProjectNameTaken(self.name().clone()));
        }

        Ok(())
    }

    /// Builds a project that a store already contains.
    #[must_use]
    pub fn from_stored(stored: StoredProject) -> Self {
        Self(stored)
    }

    /// The permanent identifier.
    #[must_use]
    pub fn id(&self) -> ProjectId {
        self.0.id
    }

    /// The name, in the case that the caller gave.
    #[must_use]
    pub fn name(&self) -> &Name {
        &self.0.name
    }

    /// The outcome, and how to reach it.
    #[must_use]
    pub fn description(&self) -> Option<&LongText> {
        self.0.description.as_ref()
    }

    /// The step in its life. No task changes it.
    #[must_use]
    pub fn status(&self) -> ProjectStatus {
        self.0.status
    }

    /// When the outcome must exist.
    #[must_use]
    pub fn target_at(&self) -> Option<Timestamp> {
        self.0.target_at
    }

    /// Says if the project gets no new work now.
    #[must_use]
    pub fn is_archived(&self) -> bool {
        self.0.is_archived
    }
}

#[cfg(test)]
mod tests {
    use std::slice::from_ref;

    use uuid::Uuid;

    use super::*;

    fn name(text: &str) -> Name {
        Name::new(text).unwrap()
    }

    fn new(id: u128, text: &str) -> NewProject {
        NewProject {
            id: ProjectId::new(Uuid::from_u128(id)),
            name: name(text),
            description: None,
            target_at: None,
        }
    }

    fn project(id: u128, text: &str) -> Project {
        Project::create(new(id, text), &[])
            .unwrap()
            .object()
            .clone()
    }

    fn renamed(text: &str) -> ProjectUpdate {
        ProjectUpdate {
            name: Some(name(text)),
            ..ProjectUpdate::default()
        }
    }

    #[test]
    fn a_new_project_is_planned() {
        let created = Project::create(new(1, "Launch"), &[]).unwrap();
        let project = created.object().clone();

        assert_eq!(project.status(), ProjectStatus::Planned);
        assert!(!project.is_archived());
        assert_eq!(created.events(), [EventData::ProjectCreated(project)]);
    }

    #[test]
    fn a_name_means_one_project_in_any_case_and_also_after_an_archive() {
        let existing = project(1, "Launch");
        let archived = existing.archive().object().clone();

        for projects in [[existing], [archived]] {
            for text in ["Launch", "lAUNCH"] {
                let taken = Err(ProjectNameTaken(name(text)));

                assert_eq!(Project::create(new(2, text), &projects), taken);
                assert_eq!(project(2, "Other").update(renamed(text), &projects), taken);
            }

            assert!(Project::create(new(2, "Launch 2"), &projects).is_ok());
        }
    }

    #[test]
    fn a_project_can_change_the_case_of_its_own_name() {
        let launch = project(1, "launch");
        let changed = launch.update(renamed("Launch"), from_ref(&launch)).unwrap();

        assert_eq!(changed.object().name(), &name("Launch"));
        assert_eq!(
            changed.events(),
            [EventData::ProjectUpdated(ProjectUpdated {
                project: launch.id(),
                name: Some(Replaced {
                    old: name("launch"),
                    new: name("Launch"),
                }),
                description: None,
                target_at: None,
            })]
        );
    }

    #[test]
    fn an_archived_project_can_still_get_new_values() {
        let archived = project(1, "Launch").archive().object().clone();

        assert!(archived.update(renamed("Start"), &[]).is_ok());
        assert_eq!(
            archived.set_status(ProjectStatus::Done).object().status(),
            ProjectStatus::Done
        );
    }

    #[test]
    fn a_project_moves_from_each_status_to_each_other_one() {
        use ProjectStatus::{Active, Canceled, Done, Planned};

        for old in [Planned, Active, Done, Canceled] {
            let project = project(1, "Launch").set_status(old).object().clone();

            for new in [Planned, Active, Done, Canceled] {
                let changed = project.set_status(new);
                let event = EventData::ProjectStatusChanged(ProjectStatusChanged {
                    project: project.id(),
                    status: Replaced { old, new },
                });

                assert_eq!(changed.object().status(), new);
                assert_eq!(
                    changed.events(),
                    Vec::from_iter((old != new).then_some(event))
                );
            }
        }
    }

    #[test]
    fn a_change_to_the_same_values_has_no_event() {
        let launch = project(1, "Launch");
        let archived = launch.archive();

        assert_eq!(archived.events(), [EventData::ProjectArchived(launch.id())]);
        assert_eq!(archived.object().archive().events(), []);
        assert_eq!(launch.restore().events(), []);
        assert_eq!(launch.update(renamed("Launch"), &[]).unwrap().events(), []);
        assert_eq!(archived.object().restore().object(), &launch);
        assert_eq!(
            archived.object().restore().events(),
            [EventData::ProjectRestored(launch.id())]
        );
    }
}
