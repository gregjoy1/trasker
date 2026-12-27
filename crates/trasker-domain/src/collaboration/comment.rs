use std::collections::HashSet;

use thiserror::Error;

use super::{Question, QuestionClosed, QuestionState};
use crate::{
    ActorId, Changed, CommentId, LaneId, LongText, Mentions, TaskId, Timestamp,
    access::{Handle, Origin},
    edit::replace,
    events::{CommentAdded, CommentEdited, CommentMentioned, EventData, Replaced},
    work::{Task, TaskKey},
};

/// A message on one task. No command deletes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment(pub(super) StoredComment);

/// The values of a comment, for code that loads one.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Comment` describe the values")]
pub struct StoredComment {
    pub id: CommentId,
    pub task: TaskId,
    pub parent: Option<CommentId>,
    pub body: LongText,
    pub author: ActorId,
    pub origin: Origin,
    pub created_at: Timestamp,
    pub edited_at: Option<Timestamp>,
    pub question: Option<Question>,
}

/// The values of a comment that does not exist yet.
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the methods of `Comment` describe the values")]
pub struct NewComment<'a> {
    pub id: CommentId,
    pub task: &'a Task,
    /// The comment that this one replies to. It must be on the same task.
    pub reply_to: Option<&'a Comment>,
    pub body: LongText,
    pub author: ActorId,
    pub origin: Origin,
    pub created_at: Timestamp,
}

/// The reason that a comment keeps its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum EditError {
    /// An actor cannot change the words of a different one.
    #[error("only the author can edit a comment")]
    NotAuthor,
    /// The two sides agreed on the text. It gives the question.
    #[error("the comment is the accepted answer of the question {0}")]
    AcceptedAnswer(CommentId),
    /// The comment is a question, and it is withdrawn.
    #[error(transparent)]
    Closed(#[from] QuestionClosed),
}

impl Comment {
    /// Adds a comment to a task. Replies have one level, so a reply to a reply
    /// belongs to the same top-level comment.
    #[must_use]
    pub fn add(new: NewComment<'_>) -> Changed<Self> {
        let NewComment {
            id,
            task,
            reply_to,
            body,
            author,
            origin,
            created_at,
        } = new;
        let comment = Self(StoredComment {
            id,
            task: task.id(),
            parent: reply_to.map(|other| other.parent().unwrap_or(other.id())),
            body,
            author,
            origin,
            created_at,
            edited_at: None,
            question: None,
        });
        let event = EventData::CommentAdded(CommentAdded {
            comment: comment.clone(),
            lane: task.lane(),
        });

        Changed::new(comment, event)
    }

    /// Replaces the text. The same text changes nothing. `parent` is the comment
    /// that this one replies to, and `lane` is the lane of the task now.
    ///
    /// # Errors
    ///
    /// Refuses each actor except the author, also an admin. Refuses the accepted
    /// answer of a question and a withdrawn question, also for the same text.
    pub fn edit(
        &self,
        editor: ActorId,
        body: LongText,
        parent: Option<&Self>,
        lane: LaneId,
        now: Timestamp,
    ) -> Result<Changed<Self>, EditError> {
        if editor != self.author() {
            return Err(EditError::NotAuthor);
        }

        if let Some(parent) = parent
            && parent.answer() == Some(self.id())
        {
            return Err(EditError::AcceptedAnswer(parent.id()));
        }

        if self
            .question()
            .is_some_and(|question| question.state == QuestionState::Withdrawn)
        {
            return Err(self.closed().into());
        }

        let mut edited = self.clone();
        let event = replace(&mut edited.0.body, body).map(|body| {
            let old = edited.0.edited_at.replace(now);

            EventData::CommentEdited(CommentEdited {
                comment: self.id(),
                lane,
                body,
                edited_at: Replaced {
                    old,
                    new: Some(now),
                },
            })
        });

        Ok(Changed::existing(edited, event))
    }

    /// The keys of the tasks that the text mentions.
    #[must_use]
    pub fn mentioned_keys(&self) -> Vec<TaskKey> {
        self.mentions().tasks().to_vec()
    }

    /// The handles that the text mentions, but not those that the text already
    /// had. `before` is the comment before an edit.
    #[must_use]
    pub fn new_handles(&self, before: Option<&Self>) -> Vec<Handle> {
        let old: HashSet<_> = before
            .into_iter()
            .flat_map(|before| before.mentions().actors().to_vec())
            .collect();
        let mut handles = self.mentions().actors().to_vec();

        handles.retain(|handle| !old.contains(handle));

        handles
    }

    /// External text mentions nothing, so that an email cannot connect itself to
    /// internal tasks.
    fn mentions(&self) -> Mentions {
        match self.origin() {
            Origin::Internal => Mentions::in_text(self.body()),
            Origin::External => Mentions::default(),
        }
    }

    /// Builds a comment that a store already contains.
    #[must_use]
    pub fn from_stored(stored: StoredComment) -> Self {
        Self(stored)
    }

    /// The permanent identifier.
    #[must_use]
    pub fn id(&self) -> CommentId {
        self.0.id
    }

    /// The task that the comment is on.
    #[must_use]
    pub fn task(&self) -> TaskId {
        self.0.task
    }

    /// The top-level comment that this one replies to.
    #[must_use]
    pub fn parent(&self) -> Option<CommentId> {
        self.0.parent
    }

    /// The message, in Markdown.
    #[must_use]
    pub fn body(&self) -> &LongText {
        &self.0.body
    }

    /// The actor that wrote it.
    #[must_use]
    pub fn author(&self) -> ActorId {
        self.0.author
    }

    /// Whether the text came from outside. It never changes.
    #[must_use]
    pub fn origin(&self) -> Origin {
        self.0.origin
    }

    /// When the author wrote it.
    #[must_use]
    pub fn created_at(&self) -> Timestamp {
        self.0.created_at
    }

    /// When the author changed the text last.
    #[must_use]
    pub fn edited_at(&self) -> Option<Timestamp> {
        self.0.edited_at
    }

    /// The values of a question, if the comment is one.
    #[must_use]
    pub fn question(&self) -> Option<&Question> {
        self.0.question.as_ref()
    }
}

impl Changed<Comment> {
    /// Adds an event for each actor that the text newly mentions. `lane` is the
    /// lane of the task now.
    #[must_use]
    pub fn mention(self, actors: &[ActorId], lane: LaneId) -> Self {
        self.and_then(|comment| {
            let events = actors.iter().map(|actor| {
                EventData::CommentMentioned(CommentMentioned {
                    comment: comment.id(),
                    lane,
                    actor: *actor,
                })
            });

            Self::existing(comment.clone(), events)
        })
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    const AUTHOR: ActorId = ActorId::new(Uuid::from_u128(1));
    const OTHER: ActorId = ActorId::new(Uuid::from_u128(2));
    const LANE: LaneId = LaneId::new(Uuid::from_u128(3));

    fn comment() -> Comment {
        Comment::from_stored(StoredComment {
            id: CommentId::new(Uuid::from_u128(4)),
            task: TaskId::new(Uuid::from_u128(5)),
            parent: None,
            body: LongText::new("Old").unwrap(),
            author: AUTHOR,
            origin: Origin::External,
            created_at: Timestamp::from_unix_millis(1),
            edited_at: None,
            question: None,
        })
    }

    fn edit(comment: &Comment, editor: ActorId, body: &str, now: i64) -> Changed<Comment> {
        let body = LongText::new(body).unwrap();

        comment
            .edit(editor, body, None, LANE, Timestamp::from_unix_millis(now))
            .unwrap()
    }

    #[test]
    fn an_edit_gives_the_old_and_the_new_values() {
        let first = edit(&comment(), AUTHOR, "New", 7);
        let second = edit(first.object(), AUTHOR, "Newer", 9);
        let [event] = second.events() else {
            unreachable!("one event for one edit")
        };

        assert_eq!(
            *event,
            EventData::CommentEdited(CommentEdited {
                comment: comment().id(),
                lane: LANE,
                body: Replaced {
                    old: LongText::new("New").unwrap(),
                    new: LongText::new("Newer").unwrap(),
                },
                edited_at: Replaced {
                    old: Some(Timestamp::from_unix_millis(7)),
                    new: Some(Timestamp::from_unix_millis(9)),
                },
            })
        );
        assert_eq!(second.object().body().as_str(), "Newer");
        assert_eq!(second.object().origin(), Origin::External);
    }

    #[test]
    fn the_same_text_changes_nothing() {
        let same = edit(&comment(), AUTHOR, "Old", 7);

        assert_eq!(same.events(), []);
        assert_eq!(*same.object(), comment());
    }

    #[test]
    fn only_the_author_edits_a_comment() {
        let body = LongText::new("New").unwrap();
        let now = Timestamp::from_unix_millis(7);

        assert_eq!(
            comment().edit(OTHER, body, None, LANE, now),
            Err(EditError::NotAuthor)
        );
    }
}
