//! Comments and questions.

mod comment;
mod question;

pub use comment::{Comment, NewComment, NotAuthor, StoredComment};
pub use question::{AskError, LastReply, NewQuestion, Question, QuestionState};
