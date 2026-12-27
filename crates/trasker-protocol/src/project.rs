use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Call, Edit, Operation, Page, PageRequest, choice::choices};

/// Makes a project. It starts as `planned`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CreateProject {
    /// The name. The case has no effect when the tracker compares names.
    pub name: String,
    /// The outcome, and how to reach it.
    pub description: Option<String>,
    /// When the outcome must exist.
    pub target_at: Option<String>,
}

impl Call for CreateProject {
    const OPERATION: Operation = Operation::ProjectCreate;

    type Response = Project;
}

/// Lists the projects that the caller can read, by name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ListProjects {
    /// Selects the project with this name, in any case.
    pub name: Option<String>,
    /// Adds the archived projects to the others.
    pub archived: bool,
    /// Selects the page.
    #[serde(flatten)]
    pub page: PageRequest,
}

impl Call for ListProjects {
    const OPERATION: Operation = Operation::ProjectList;

    type Response = Page<ProjectRow>;
}

/// Shows one project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ShowProject {
    /// The identifier of the project. It is a part of the path.
    pub project: String,
}

impl Call for ShowProject {
    const OPERATION: Operation = Operation::ProjectShow;

    type Response = Project;
}

/// Changes the values of a project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UpdateProject {
    /// The identifier of the project. It is a part of the path.
    pub project: String,
    /// The new name. A project always has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The outcome, and how to reach it.
    #[serde(skip_serializing_if = "Edit::is_keep")]
    pub description: Edit<String>,
    /// When the outcome must exist.
    #[serde(skip_serializing_if = "Edit::is_keep")]
    pub target_at: Edit<String>,
}

impl Call for UpdateProject {
    const OPERATION: Operation = Operation::ProjectUpdate;

    type Response = Project;
}

/// Moves a project to a status.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SetProjectStatus {
    /// The identifier of the project. It is a part of the path.
    pub project: String,
    /// The new status.
    pub status: ProjectStatus,
}

impl Call for SetProjectStatus {
    const OPERATION: Operation = Operation::ProjectSetStatus;

    type Response = Project;
}

/// Stops new work for a project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ArchiveProject {
    /// The identifier of the project. It is a part of the path.
    pub project: String,
}

impl Call for ArchiveProject {
    const OPERATION: Operation = Operation::ProjectArchive;

    type Response = Project;
}

/// Permits new work for an archived project again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RestoreProject {
    /// The identifier of the project. It is a part of the path.
    pub project: String,
}

impl Call for RestoreProject {
    const OPERATION: Operation = Operation::ProjectRestore;

    type Response = Project;
}

/// A collection of work for one outcome.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    /// The permanent identifier.
    pub id: Uuid,
    /// The name, in the case that the caller gave.
    pub name: String,
    /// The outcome, and how to reach it.
    pub description: Option<String>,
    /// The step in its life.
    pub status: ProjectStatus,
    /// When the outcome must exist.
    pub target_at: Option<String>,
    /// Says that the project gets no new work now.
    pub archived: bool,
}

/// A project in a list. A description can be long, so the row has none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRow {
    /// The permanent identifier.
    pub id: Uuid,
    /// The name, in the case that the caller gave.
    pub name: String,
    /// Says that the full project has a description.
    pub has_description: bool,
    /// The step in its life.
    pub status: ProjectStatus,
    /// When the outcome must exist.
    pub target_at: Option<String>,
    /// Says that the project gets no new work now.
    pub archived: bool,
}

/// A project in the reply for a different object.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkedProject {
    /// The permanent identifier.
    pub id: Uuid,
    /// The name, in the case that the caller gave.
    pub name: String,
}

choices! {
    /// The step in the life of a project. No one can add a different one.
    ProjectStatus {
        /// No one works on it yet.
        Planned = "planned",
        /// The work is in progress.
        Active = "active",
        /// The outcome exists.
        Done = "done",
        /// No one will make the outcome.
        Canceled = "canceled",
    }
}
