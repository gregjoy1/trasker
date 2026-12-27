use std::fmt;

use serde_json::{Value, json};
use trasker_domain::{CommentId, work::TaskKey};
use trasker_protocol::LinkedActor;

use crate::store::ListedComment;

/// The key of a task does not name one question, because the task has no open
/// question to or from the caller, or more than one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AmbiguousQuestions {
    task: TaskKey,
    questions: Vec<OpenQuestion>,
}

/// What a caller must know to select a question.
#[derive(Clone, Debug, PartialEq, Eq)]
struct OpenQuestion {
    id: CommentId,
    author: LinkedActor,
    asked: LinkedActor,
    /// The start of its text.
    start: String,
}

impl AmbiguousQuestions {
    pub(super) fn new(task: TaskKey, questions: &[ListedComment]) -> Self {
        Self {
            task,
            questions: questions.iter().filter_map(OpenQuestion::new).collect(),
        }
    }

    pub(crate) fn details(&self) -> [(&'static str, Value); 2] {
        let questions: Vec<_> = self
            .questions
            .iter()
            .map(|question| {
                json!({
                    "id": question.id.as_uuid(),
                    "author": question.author,
                    "asked_actor": question.asked,
                    "body": question.start,
                })
            })
            .collect();

        [
            ("task", self.task.to_string().into()),
            ("questions", questions.into()),
        ]
    }
}

impl OpenQuestion {
    fn new(listed: &ListedComment) -> Option<Self> {
        let ListedComment {
            comment,
            author,
            asked,
            ..
        } = listed;

        Some(Self {
            id: comment.id(),
            author: LinkedActor {
                id: comment.author().as_uuid(),
                handle: author.to_string(),
            },
            asked: LinkedActor {
                id: comment.question()?.asked.as_uuid(),
                handle: asked.as_ref()?.to_string(),
            },
            start: start_of(comment.body().as_str()),
        })
    }
}

impl fmt::Display for AmbiguousQuestions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { task, questions } = self;

        if questions.is_empty() {
            return write!(
                formatter,
                "{task} has no open question to you or from you, or it is closed, so nothing \
                 changed. To reply to a question of others or on a closed task, give the \
                 identifier of the question: trasker comment list {task}"
            );
        }

        write!(
            formatter,
            "{task} has {} open questions to you or from you, so nothing changed. Give the \
             identifier of one of them:",
            questions.len()
        )?;

        for question in questions {
            write!(
                formatter,
                "\n  {}  {} asks {}: {}",
                question.id, question.author.handle, question.asked.handle, question.start
            )?;
        }

        Ok(())
    }
}

/// The start of a long text on one line, which is sufficient to know it again.
fn start_of(text: &str) -> String {
    const MAX_CHARACTERS: usize = 80;

    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");

    match line.char_indices().nth(MAX_CHARACTERS) {
        Some((end, _)) => format!("{}...", &line[..end]),
        None => line,
    }
}
