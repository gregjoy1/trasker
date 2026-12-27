use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{ArtifactParent, Call, CommentedTask, Operation, Origin, Page, PageRequest};

/// Finds tasks, comments, questions, projects and artifacts by their words. The
/// best match is first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Search {
    /// The words. An object matches if it has all of them.
    pub text: String,
    /// Selects the page.
    #[serde(flatten)]
    pub page: PageRequest,
}

impl Call for Search {
    const OPERATION: Operation = Operation::Search;

    type Response = Page<SearchRow>;
}

/// An object that has all the words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchRow {
    /// The object.
    #[serde(flatten)]
    pub object: FoundObject,
    /// A short part of the description or of the comment on one line, near the
    /// words if they are there. An artifact has none.
    pub excerpt: Option<String>,
    /// Whether the object or its description came from outside.
    pub origin: Origin,
}

/// The type of a found object, and its name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FoundObject {
    /// A task.
    Task {
        /// The permanent identifier.
        id: Uuid,
        /// The visible name.
        key: String,
        /// What to do, in one line.
        title: String,
    },
    /// A comment that asks nothing.
    Comment {
        /// The permanent identifier.
        id: Uuid,
        /// The task that it is on.
        task: CommentedTask,
    },
    /// A question.
    Question {
        /// The permanent identifier.
        id: Uuid,
        /// The task that it is on.
        task: CommentedTask,
    },
    /// A project.
    Project {
        /// The permanent identifier.
        id: Uuid,
        /// The name.
        name: String,
        /// Says that new data cannot use it now.
        archived: bool,
    },
    /// An artifact.
    Artifact {
        /// The permanent identifier.
        id: Uuid,
        /// What it is, in one line.
        title: String,
        /// The object that it belongs to.
        parent: ArtifactParent,
        /// Says that lists hide it.
        archived: bool,
    },
}
