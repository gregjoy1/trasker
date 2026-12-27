use thiserror::Error;

use super::{Comment, StoredComment};
use crate::{
    ActorId, Changed, CommentId, LaneId, LongText, Name, Timestamp,
    access::{Access, Actor, ActorState, Level, Origin, Scope},
    edit::replace,
    events::{EventData, QuestionAnswered, QuestionAsked, QuestionReplied, Replaced},
    work::Task,
};

/// What a top-level comment has more if it asks one actor something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// The actor that must reply.
    pub asked: ActorId,
    /// The session that asked. It lets sessions of one actor find their own
    /// questions.
    pub session: Option<Name>,
    /// How far the question is.
    pub state: QuestionState,
    /// The newest comment below the question.
    pub last_reply: Option<LastReply>,
    /// The accepted reply. Only an answered question has one.
    pub answer: Option<CommentId>,
}

/// How far a question is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuestionState {
    /// It still needs an answer.
    Open,
    /// One of the two sides accepted a reply.
    Answered,
}

/// What a new answer does with an older one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OldAnswer {
    /// The older one stays, so the tracker refuses the new one.
    Keep,
    /// The new one replaces it.
    Replace,
}

/// The newest reply to a question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Comment` describe the values")]
pub struct LastReply {
    pub id: CommentId,
    pub author: ActorId,
    pub created_at: Timestamp,
}

/// The values of a question that does not exist yet.
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the methods of `Comment` describe the values")]
pub struct NewQuestion<'a> {
    pub id: CommentId,
    pub task: &'a Task,
    pub body: LongText,
    pub author: ActorId,
    pub asked: &'a Actor,
    /// The access of the asked actor.
    pub asked_access: &'a Access,
    pub session: Option<Name>,
    pub origin: Origin,
    pub created_at: Timestamp,
}

/// The reason that an actor cannot ask a different one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum AskError {
    /// No one else would see that the question waits.
    #[error("an actor cannot ask itself")]
    ToSelf,
    /// The actor could not reply.
    #[error("the asked actor cannot comment on the task")]
    ActorLacksAccess,
}

/// The question has an answer. It gives the question and the answer, so that a
/// caller can read them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("the question {question} has the answer {answer}")]
#[expect(missing_docs, reason = "the text of the type describes the values")]
pub struct QuestionClosed {
    pub question: CommentId,
    pub answer: CommentId,
}

/// The reason that a reply does not become the answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum AnswerError {
    /// Only the two sides know if a reply answers the question.
    #[error("only the asker and the asked actor can accept a reply")]
    OtherActor,
    /// The comment is not below this question.
    #[error("the comment is not a reply to the question")]
    NotReply,
    /// The caller did not say that it wants to replace the answer.
    #[error(transparent)]
    Closed(#[from] QuestionClosed),
}

impl Comment {
    /// Asks one actor a question on a task.
    ///
    /// # Errors
    ///
    /// Refuses a question to its own author, and to an actor that is not active
    /// or does not have `comment`. Later changes to the actor have no effect on
    /// the question.
    pub fn ask(new: NewQuestion<'_>) -> Result<Changed<Self>, AskError> {
        let NewQuestion {
            id,
            task,
            body,
            author,
            asked,
            asked_access,
            session,
            origin,
            created_at,
        } = new;

        if asked.id() == author {
            return Err(AskError::ToSelf);
        }

        let can_reply = asked.state() == ActorState::Active
            && asked_access.permits(Level::Comment, Scope::Lane(task.lane()));

        if !can_reply {
            return Err(AskError::ActorLacksAccess);
        }

        let question = Self::from_stored(StoredComment {
            id,
            task: task.id(),
            parent: None,
            body,
            author,
            origin,
            created_at,
            edited_at: None,
            question: Some(Question {
                asked: asked.id(),
                session,
                state: QuestionState::Open,
                last_reply: None,
                answer: None,
            }),
        });
        let event = EventData::QuestionAsked(QuestionAsked {
            question: question.clone(),
            lane: task.lane(),
        });

        Ok(Changed::new(question, event))
    }

    /// Records a new reply below this comment. Only a question needs this, so
    /// each other comment gives `None`. `lane` is the lane of the task now.
    #[must_use]
    pub fn record_reply(&self, reply: &Self, lane: LaneId) -> Option<Changed<Self>> {
        let mut question = self.clone();
        let new = LastReply {
            id: reply.id(),
            author: reply.author(),
            created_at: reply.created_at(),
        };
        let old = question.0.question.as_mut()?.last_reply.replace(new);
        let event = EventData::QuestionReplied(QuestionReplied {
            question: self.id(),
            lane,
            last_reply: Replaced {
                old: old.map(|reply| reply.id),
                new: Some(new.id),
            },
        });

        Some(Changed::existing(question, [event]))
    }

    /// Makes a reply the answer of this question. `lane` is the lane of the task
    /// now.
    ///
    /// The answer that the question has changes nothing with
    /// [`OldAnswer::Replace`].
    ///
    /// # Errors
    ///
    /// Refuses each actor except the asker and the asked one, also an admin.
    /// Refuses a comment that is not below this question, and an answered
    /// question with [`OldAnswer::Keep`].
    pub fn accept(
        &self,
        reply: &Self,
        actor: ActorId,
        old_answer: OldAnswer,
        lane: LaneId,
    ) -> Result<Changed<Self>, AnswerError> {
        let mut answered = self.clone();
        let Some(question) = answered.0.question.as_mut() else {
            return Err(AnswerError::NotReply);
        };

        if ![self.author(), question.asked].contains(&actor) {
            return Err(AnswerError::OtherActor);
        }

        if reply.parent() != Some(self.id()) {
            return Err(AnswerError::NotReply);
        }

        if let Some(answer) = question.answer
            && old_answer == OldAnswer::Keep
        {
            let question = self.id();

            return Err(QuestionClosed { question, answer }.into());
        }

        question.state = QuestionState::Answered;

        let event = replace(&mut question.answer, Some(reply.id())).map(|answer| {
            EventData::QuestionAnswered(QuestionAnswered {
                question: self.id(),
                lane,
                answer,
            })
        });

        Ok(Changed::existing(answered, event))
    }

    /// The accepted reply, if this is an answered question.
    #[must_use]
    pub fn answer(&self) -> Option<CommentId> {
        self.question().and_then(|question| question.answer)
    }

    /// Says if an actor must react: it asked or was asked, the question is open,
    /// and a different actor wrote last.
    #[must_use]
    pub fn is_turn_of(&self, actor: ActorId) -> bool {
        self.question().is_some_and(|question| {
            let last_writer = question
                .last_reply
                .map_or(self.author(), |reply| reply.author);

            question.state == QuestionState::Open
                && [self.author(), question.asked].contains(&actor)
                && last_writer != actor
        })
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::TaskId;

    const ASKER: ActorId = ActorId::new(Uuid::from_u128(1));
    const ASKED: ActorId = ActorId::new(Uuid::from_u128(2));
    const THIRD: ActorId = ActorId::new(Uuid::from_u128(3));
    const LANE: LaneId = LaneId::new(Uuid::from_u128(4));

    fn comment(id: u128, author: ActorId, question: Option<Question>) -> Comment {
        Comment::from_stored(StoredComment {
            id: CommentId::new(Uuid::from_u128(id)),
            task: TaskId::new(Uuid::from_u128(5)),
            parent: None,
            body: LongText::new("7 or 30 days?").unwrap(),
            author,
            origin: Origin::Internal,
            created_at: Timestamp::from_unix_millis(1),
            edited_at: None,
            question,
        })
    }

    fn question() -> Comment {
        let question = Question {
            asked: ASKED,
            session: None,
            state: QuestionState::Open,
            last_reply: None,
            answer: None,
        };

        comment(10, ASKER, Some(question))
    }

    fn turns(question: &Comment) -> [bool; 3] {
        [ASKER, ASKED, THIRD].map(|actor| question.is_turn_of(actor))
    }

    #[test]
    fn it_is_the_turn_of_each_side_if_a_different_actor_wrote_last() {
        let new = question();

        assert_eq!(turns(&new), [false, true, false]);

        for (author, expected) in [
            (ASKED, [true, false, false]),
            (ASKER, [false, true, false]),
            (THIRD, [true, true, false]),
        ] {
            let replied = new
                .record_reply(&comment(11, author, None), LANE)
                .unwrap()
                .object()
                .clone();

            assert_eq!(turns(&replied), expected, "{author} wrote last");
        }
    }

    #[test]
    fn a_reply_gives_the_old_and_the_new_last_reply() {
        let first = comment(11, ASKED, None);
        let second = comment(12, ASKER, None);
        let once = question().record_reply(&first, LANE).unwrap();
        let twice = once.object().record_reply(&second, LANE).unwrap();

        assert_eq!(
            twice.events(),
            [EventData::QuestionReplied(QuestionReplied {
                question: question().id(),
                lane: LANE,
                last_reply: Replaced {
                    old: Some(first.id()),
                    new: Some(second.id()),
                },
            })]
        );
    }

    #[test]
    fn a_comment_that_asks_nothing_has_no_turn_and_records_no_reply() {
        let usual = comment(10, ASKER, None);

        assert_eq!(turns(&usual), [false; 3]);
        assert_eq!(usual.record_reply(&comment(11, ASKED, None), LANE), None);
    }
}
