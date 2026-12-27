//! Comments and questions.

mod comment;
mod question;

pub use comment::{Comment, EditError, NewComment, StoredComment};
pub use question::{
    AnswerError, AskError, LastReply, NewQuestion, OldAnswer, Question, QuestionClosed,
    QuestionState,
};
