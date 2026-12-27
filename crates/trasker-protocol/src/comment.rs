use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Call, ExternalOrigin, LinkedActor, ObjectId, Operation, Origin, Page, PageRequest,
    QuestionState,
};

/// Adds a top-level comment to a task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AddComment {
    /// The key or the identifier of the task.
    pub task: String,
    /// The message, in Markdown.
    pub body: String,
    /// Marks the text as external. Without it, the comment has the origin of
    /// the actor that writes it.
    pub origin: Option<ExternalOrigin>,
}

impl Call for AddComment {
    const OPERATION: Operation = Operation::CommentAdd;

    type Response = Comment;
}

/// Adds a comment to the same task, below a different one. Replies have one
/// level, so a reply to a reply gets the same parent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReplyToComment {
    /// The identifier of the other comment. It is a part of the path.
    pub comment: String,
    /// The message, in Markdown.
    pub body: String,
    /// Marks the text as external. Without it, the comment has the origin of
    /// the actor that writes it.
    pub origin: Option<ExternalOrigin>,
}

impl Call for ReplyToComment {
    const OPERATION: Operation = Operation::CommentReply;

    type Response = Comment;
}

/// Replaces the text of a comment. Only its author can do this.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EditComment {
    /// The identifier of the comment. It is a part of the path.
    pub comment: String,
    /// The new message, in Markdown.
    pub body: String,
}

impl Call for EditComment {
    const OPERATION: Operation = Operation::CommentEdit;

    type Response = Comment;
}

/// Lists the comments of a task and their replies, from the oldest to the
/// newest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ListComments {
    /// The key or the identifier of the task.
    pub task: String,
    /// Selects the page.
    #[serde(flatten)]
    pub page: PageRequest,
}

impl Call for ListComments {
    const OPERATION: Operation = Operation::CommentList;

    type Response = Page<Comment>;
}

/// A message on one task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    /// The permanent identifier. A comment has no short name.
    pub id: Uuid,
    /// The task that the comment is on.
    pub task: CommentedTask,
    /// The top-level comment that this one replies to.
    pub parent: Option<ObjectId>,
    /// The message, in Markdown.
    pub body: String,
    /// The actor that wrote it.
    pub author: LinkedActor,
    /// Whether the text came from outside.
    pub origin: Origin,
    /// When the author wrote it, in UTC.
    pub created_at: String,
    /// When the author changed the text last, in UTC.
    pub edited_at: Option<String>,
    /// The values of a question, if the comment is one. `ListQuestions` and
    /// `ShowQuestion` give the others.
    pub question: Option<CommentQuestion>,
}

/// What a comment has more if it is a question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentQuestion {
    /// The actor that must reply.
    pub asked_actor: LinkedActor,
    /// How far the question is.
    pub state: QuestionState,
}

/// The task of a comment. The caller can always read it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentedTask {
    /// The permanent identifier.
    pub id: Uuid,
    /// The visible name, such as `ENG-12`.
    pub key: String,
}
