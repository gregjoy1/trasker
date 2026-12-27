use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Call, Comment, CommentedTask, ExternalOrigin, LinkedActor, NewArtifact, ObjectId, Operation,
    Origin, Page, PageRequest, choice::choices,
};

/// Asks one actor a question on a task. The session of the command is the
/// session of the question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AskQuestion {
    /// The key or the identifier of the task.
    pub task: String,
    /// The handle or the identifier of the actor that must reply. It needs
    /// `comment` on the task.
    pub asked_actor: String,
    /// The question, in Markdown.
    pub body: String,
    /// Marks the text as external. Without it, the question has the origin of
    /// the actor that asks it.
    pub origin: Option<ExternalOrigin>,
    /// The links and the files that belong to it from the start. They need `work`
    /// on the task. A file must be an [`Upload`](crate::Upload) of the caller.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub artifacts: Vec<NewArtifact>,
}

impl Call for AskQuestion {
    const OPERATION: Operation = Operation::QuestionAsk;

    type Response = Question;
}

/// Adds a comment below a question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReplyToQuestion {
    /// The identifier of the question, or the key of a task with exactly one open
    /// question to or from the caller. It is a part of the path.
    pub question: String,
    /// The message, in Markdown.
    pub body: String,
    /// Marks the text as external. Without it, the reply has the origin of the
    /// actor that writes it.
    pub origin: Option<ExternalOrigin>,
    /// Makes the reply the answer of the question, in the same command.
    pub accept: bool,
    /// With `accept`, replaces an answer that the question already has.
    pub replace: bool,
}

impl Call for ReplyToQuestion {
    const OPERATION: Operation = Operation::QuestionReply;

    type Response = Question;
}

/// Makes a reply the answer of a question. Only the asker and the asked actor can
/// do this.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AcceptReply {
    /// The identifier of the question. It is a part of the path.
    pub question: String,
    /// The identifier of the reply.
    pub reply: String,
    /// Replaces an answer that the question already has.
    pub replace: bool,
}

impl Call for AcceptReply {
    const OPERATION: Operation = Operation::QuestionAccept;

    type Response = Question;
}

/// Ends an open question without an answer. The asker or an admin of the lane can
/// do this, and no one can undo it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WithdrawQuestion {
    /// The identifier of the question. It is a part of the path.
    pub question: String,
}

impl Call for WithdrawQuestion {
    const OPERATION: Operation = Operation::QuestionWithdraw;

    type Response = Question;
}

/// Reads one question with all its replies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ShowQuestion {
    /// The identifier of the question. It is a part of the path.
    pub question: String,
}

impl Call for ShowQuestion {
    const OPERATION: Operation = Operation::QuestionShow;

    type Response = Question;
}

/// Lists the open questions to and from the caller on open tasks, from the
/// oldest to the newest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ListQuestions {
    /// The key or the identifier of a task. Without it, all tasks.
    pub task: Option<String>,
    /// Selects only the questions where it is the turn of the caller.
    pub my_turn: bool,
    /// Selects only the questions that this session of the caller asked.
    pub session: Option<String>,
    /// Selects the page.
    #[serde(flatten)]
    pub page: PageRequest,
}

impl Call for ListQuestions {
    const OPERATION: Operation = Operation::QuestionList;

    type Response = Page<QuestionRow>;
}

/// A question with all its replies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    /// The question itself.
    #[serde(flatten)]
    pub row: QuestionRow,
    /// The replies, from the oldest to the newest.
    pub replies: Vec<Comment>,
}

/// A question in a list or in a task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionRow {
    /// The permanent identifier. It is also the identifier of the comment that
    /// asks.
    pub id: Uuid,
    /// The task that the question is on.
    pub task: CommentedTask,
    /// How far the question is.
    pub state: QuestionState,
    /// The question, in Markdown.
    pub body: String,
    /// The actor that asked.
    pub author: LinkedActor,
    /// The session that asked.
    pub session: Option<String>,
    /// The actor that must reply.
    pub asked_actor: LinkedActor,
    /// The newest reply.
    pub last_reply: Option<LastReply>,
    /// The accepted reply. Only an answered question has one.
    pub answer: Option<ObjectId>,
    /// Says that the caller asked or was asked, that the question is open, and
    /// that a different actor wrote last.
    pub is_my_turn: bool,
    /// Whether the text came from outside.
    pub origin: Origin,
    /// When the author asked, in UTC.
    pub created_at: String,
    /// When the author changed the text last, in UTC.
    pub edited_at: Option<String>,
}

/// Who wrote the newest reply to a question. `ShowQuestion` gives its text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastReply {
    /// The permanent identifier of the comment.
    pub id: Uuid,
    /// The actor that wrote it.
    pub author: LinkedActor,
    /// When the author wrote it, in UTC.
    pub created_at: String,
}

choices! {
    /// How far a question is.
    QuestionState {
        /// It still needs an answer.
        Open = "open",
        /// One of the two sides accepted a reply.
        Answered = "answered",
        /// No one needs an answer. This is final.
        Withdrawn = "withdrawn",
    }
}
