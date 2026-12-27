use thiserror::Error;

use super::{Comment, StoredComment};
use crate::{
    ActorId, Changed, CommentId, LaneId, LongText, Name, Timestamp,
    access::{Access, Actor, ActorState, Level, Origin, Scope},
    edit::replace,
    events::{
        EventData, QuestionAnswered, QuestionAsked, QuestionReplied, QuestionWithdrawn, Replaced,
    },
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
    /// No one needs an answer. This is final.
    Withdrawn,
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

/// The question has an answer, or it is withdrawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("the question {question} is closed")]
pub struct QuestionClosed {
    /// The question.
    pub question: CommentId,
    /// The answer. A withdrawn question has none.
    pub answer: Option<CommentId>,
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
    /// The question is withdrawn, or the caller did not say that it wants to
    /// replace the answer.
    #[error(transparent)]
    Closed(#[from] QuestionClosed),
}

/// The reason that a question stays open or closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum WithdrawError {
    /// A different actor asked. Then the caller needs `admin` on the lane.
    #[error("only the asker or a lane admin can withdraw a question")]
    NeedsAdmin,
    /// The question has an answer, or it is withdrawn already.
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
    ///
    /// # Errors
    ///
    /// Refuses a reply to a withdrawn question.
    pub fn record_reply(
        &self,
        reply: &Self,
        lane: LaneId,
    ) -> Result<Option<Changed<Self>>, QuestionClosed> {
        if !self.accepts_replies() {
            return Err(self.closed());
        }

        let mut replied = self.clone();
        let Some(question) = replied.0.question.as_mut() else {
            return Ok(None);
        };

        let new = LastReply {
            id: reply.id(),
            author: reply.author(),
            created_at: reply.created_at(),
        };
        let old = question.last_reply.replace(new);
        let event = EventData::QuestionReplied(QuestionReplied {
            question: self.id(),
            lane,
            last_reply: Replaced {
                old: old.map(|reply| reply.id),
                new: Some(new.id),
            },
        });

        Ok(Some(Changed::existing(replied, [event])))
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
    /// question with [`OldAnswer::Keep`]. A withdrawn question gets no answer.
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

        // Before the check of the actor, which would show that a hidden comment exists.
        if reply.parent() != Some(self.id()) {
            return Err(AnswerError::NotReply);
        }

        if ![self.author(), question.asked].contains(&actor) {
            return Err(AnswerError::OtherActor);
        }

        let can_change = match question.state {
            QuestionState::Open => true,
            QuestionState::Answered => old_answer == OldAnswer::Replace,
            QuestionState::Withdrawn => false,
        };

        if !can_change {
            return Err(self.closed().into());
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

    /// Ends this open question without an answer. A comment that asks nothing
    /// stays the same. `access` is that of the actor, and `lane` is the lane of
    /// the task now.
    ///
    /// # Errors
    ///
    /// Refuses each actor except the asker and an admin of the lane, who can end a
    /// question whose asker is gone. Refuses an answered question, because work
    /// perhaps used its answer, and a withdrawn one.
    pub fn withdraw(
        &self,
        actor: ActorId,
        access: &Access,
        lane: LaneId,
    ) -> Result<Changed<Self>, WithdrawError> {
        let mut withdrawn = self.clone();
        let Some(question) = withdrawn.0.question.as_mut() else {
            return Ok(Changed::existing(withdrawn, []));
        };

        if actor != self.author() && !access.permits(Level::Admin, Scope::Lane(lane)) {
            return Err(WithdrawError::NeedsAdmin);
        }

        if question.state != QuestionState::Open {
            return Err(self.closed().into());
        }

        question.state = QuestionState::Withdrawn;

        let event = EventData::QuestionWithdrawn(QuestionWithdrawn {
            question: self.id(),
            lane,
        });

        Ok(Changed::existing(withdrawn, [event]))
    }

    /// The error for a change that this question refuses.
    pub(super) fn closed(&self) -> QuestionClosed {
        QuestionClosed {
            question: self.id(),
            answer: self.answer(),
        }
    }

    /// Says if a caller can write a reply below this top-level comment. Only a
    /// withdrawn question refuses it.
    #[must_use]
    pub fn accepts_replies(&self) -> bool {
        !self.is_withdrawn()
    }

    pub(super) fn is_withdrawn(&self) -> bool {
        self.question()
            .is_some_and(|question| question.state == QuestionState::Withdrawn)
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
    use crate::{GrantId, TaskId, access::Grant};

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
        let once = question().record_reply(&first, LANE).unwrap().unwrap();
        let twice = once.object().record_reply(&second, LANE).unwrap().unwrap();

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
        assert_eq!(
            usual.record_reply(&comment(11, ASKED, None), LANE),
            Ok(None)
        );
    }

    #[test]
    fn only_the_asker_and_a_lane_admin_withdraw_a_question() {
        let withdraw = |actor, level| {
            let id = GrantId::new(Uuid::from_u128(6));
            let grant = Grant::give(id, actor, level, Scope::Lane(LANE));
            let access = Access::new(vec![grant.object().clone()]);

            question().withdraw(actor, &access, LANE)
        };

        for (actor, level) in [(ASKER, Level::Comment), (THIRD, Level::Admin)] {
            let withdrawn = withdraw(actor, level).unwrap();
            let state = withdrawn.object().question().unwrap().state;

            assert_eq!(state, QuestionState::Withdrawn, "{actor}");
        }

        for actor in [ASKED, THIRD] {
            assert_eq!(withdraw(actor, Level::Work), Err(WithdrawError::NeedsAdmin));
        }
    }

    #[test]
    fn only_a_withdrawn_question_accepts_no_reply() {
        let reply = comment(11, ASKED, None);
        let withdrawn = question()
            .withdraw(ASKER, &Access::new(Vec::new()), LANE)
            .unwrap()
            .object()
            .clone();

        assert!(comment(10, ASKER, None).accepts_replies());
        assert!(question().accepts_replies());
        assert!(!withdrawn.accepts_replies());
        assert_eq!(
            withdrawn.record_reply(&reply, LANE),
            Err(QuestionClosed {
                question: withdrawn.id(),
                answer: None,
            })
        );
    }
}
