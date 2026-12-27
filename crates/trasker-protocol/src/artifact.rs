use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Call, CommentedTask, ExternalOrigin, LinkedActor, LinkedProject, ObjectId, Operation, Origin,
    Page, PageRequest, choice::choices,
};

/// Adds a link to a task, a comment or a project. The request must have exactly
/// one of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AddArtifact {
    /// The key or the identifier of the task.
    pub task: Option<String>,
    /// The identifier of the comment.
    pub comment: Option<String>,
    /// The name or the identifier of the project.
    pub project: Option<String>,
    /// What it is, in one line.
    pub title: String,
    /// A link to something in a different system. The tracker never opens it.
    pub uri: String,
    /// What the work does with it.
    pub usage: ArtifactUsage,
    /// The type of the content, in words of the caller, such as `pull_request`.
    pub kind: Option<String>,
    /// Marks the content as external. Without it, the artifact has the origin of
    /// the actor that adds it.
    pub origin: Option<ExternalOrigin>,
    /// The identifier of the older artifact that this one replaces. It must
    /// belong to the same task, to one of its comments, or to the same project.
    pub replaces: Option<String>,
}

impl Call for AddArtifact {
    const OPERATION: Operation = Operation::ArtifactAdd;

    type Response = Artifact;
}

/// Lists the artifacts of a task and its comments, of one comment, or of a
/// project, from the oldest to the newest. The request must have exactly one of
/// them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ListArtifacts {
    /// The key or the identifier of the task.
    pub task: Option<String>,
    /// The identifier of the comment.
    pub comment: Option<String>,
    /// The name or the identifier of the project.
    pub project: Option<String>,
    /// Adds the archived artifacts to the others.
    pub archived: bool,
    /// Selects the page.
    #[serde(flatten)]
    pub page: PageRequest,
}

impl Call for ListArtifacts {
    const OPERATION: Operation = Operation::ArtifactList;

    type Response = Page<Artifact>;
}

/// Shows one artifact, also an archived one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ShowArtifact {
    /// The identifier of the artifact. It is a part of the path.
    pub artifact: String,
}

impl Call for ShowArtifact {
    const OPERATION: Operation = Operation::ArtifactShow;

    type Response = Artifact;
}

/// Hides an artifact in lists.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ArchiveArtifact {
    /// The identifier of the artifact. It is a part of the path.
    pub artifact: String,
}

impl Call for ArchiveArtifact {
    const OPERATION: Operation = Operation::ArtifactArchive;

    type Response = Artifact;
}

/// Shows an archived artifact in lists again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RestoreArtifact {
    /// The identifier of the artifact. It is a part of the path.
    pub artifact: String,
}

impl Call for RestoreArtifact {
    const OPERATION: Operation = Operation::ArtifactRestore;

    type Response = Artifact;
}

/// A link that work uses or produces. No command changes its content.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    /// The permanent identifier. An artifact has no short name.
    pub id: Uuid,
    /// The object that it belongs to.
    pub parent: ArtifactParent,
    /// What it is, in one line.
    pub title: String,
    /// A link to something in a different system.
    pub uri: String,
    /// What the work does with it.
    pub usage: ArtifactUsage,
    /// The type of the content, in words of the caller.
    pub kind: Option<String>,
    /// Whether the content came from outside.
    pub origin: Origin,
    /// The older artifact that this one replaces.
    pub replaces: Option<ObjectId>,
    /// The actor that added it.
    pub created_by: LinkedActor,
    /// When the actor added it, in UTC.
    pub created_at: String,
    /// Says that new data cannot use it now.
    pub archived: bool,
}

/// The object that an artifact belongs to. The caller can always read it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ArtifactParent {
    /// A task.
    Task(CommentedTask),
    /// A comment.
    Comment {
        /// The permanent identifier.
        id: Uuid,
        /// The task that the comment is on.
        task: CommentedTask,
    },
    /// A project.
    Project(LinkedProject),
}

choices! {
    /// What the work does with an artifact.
    ArtifactUsage {
        /// The work uses it.
        Input = "input",
        /// The work produces it.
        Output = "output",
    }
}
