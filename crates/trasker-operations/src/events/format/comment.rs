//! The format of the events of a comment and of a question.

use serde::{Deserialize, Serialize};
use trasker_domain::{
    ActorId, CommentId, LongText, TaskId, Timestamp,
    collaboration::{Comment, Question, QuestionState, StoredComment},
    events::{
        CommentAdded, CommentEdited, CommentMentioned, EventData, QuestionAnswered, QuestionAsked,
        QuestionReplied, QuestionWithdrawn, Replaced,
    },
};
use uuid::Uuid;

use super::{
    FormatError, StoredData, Values, created_name, only_lane, parse, read_name, read_optional_text,
    replaced, replaced_optional,
};
use crate::stored_name::StoredName;

#[derive(Debug, Serialize, Deserialize)]
struct CommentChanges {
    task: Values<Uuid>,
    parent: Values<Uuid>,
    body: Values<String>,
    author: Values<Uuid>,
    origin: Values<String>,
    created_at: Values<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
struct CommentTextChanges {
    body: Values<String>,
    edited_at: Values<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
struct CommentMentionChanges {
    actor: Values<Uuid>,
}

/// The values of the comment that asks, and those that only a question has.
#[derive(Debug, Serialize, Deserialize)]
struct QuestionChanges {
    #[serde(flatten)]
    comment: CommentChanges,
    asked_actor: Values<Uuid>,
    session: Values<String>,
    state: Values<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ReplyChanges {
    last_reply: Values<Uuid>,
}

/// The state of the question follows from the old answer.
#[derive(Debug, Serialize, Deserialize)]
struct AnswerChanges {
    answer: Values<Uuid>,
}

#[derive(Debug, Serialize, Deserialize)]
struct StateChanges {
    state: Values<String>,
}

pub(super) fn encode_added(change: &CommentAdded) -> serde_json::Result<String> {
    serde_json::to_string(&created(&change.comment))
}

pub(super) fn encode_asked(change: &QuestionAsked) -> Result<String, FormatError> {
    let question = change
        .question
        .question()
        .ok_or(FormatError::Field("asked_actor"))?;
    let session = question.session.as_ref().map(ToString::to_string);

    Ok(serde_json::to_string(&QuestionChanges {
        comment: created(&change.question),
        asked_actor: Values::created(question.asked.as_uuid()),
        session: Values::created_optional(session),
        state: created_name(question.state),
    })?)
}

pub(super) fn encode_replied(change: &QuestionReplied) -> serde_json::Result<String> {
    serde_json::to_string(&ReplyChanges {
        last_reply: replaced_optional(&change.last_reply, |reply| reply.as_uuid()),
    })
}

pub(super) fn encode_answered(change: &QuestionAnswered) -> serde_json::Result<String> {
    serde_json::to_string(&AnswerChanges {
        answer: replaced_optional(&change.answer, |answer| answer.as_uuid()),
    })
}

pub(super) fn encode_withdrawn() -> serde_json::Result<String> {
    let state = Replaced {
        old: QuestionState::Open,
        new: QuestionState::Withdrawn,
    };

    serde_json::to_string(&StateChanges {
        state: replaced(&state, |state| state.stored_name().to_owned()),
    })
}

fn created(comment: &Comment) -> CommentChanges {
    CommentChanges {
        task: Values::created(comment.task().as_uuid()),
        parent: Values::created_optional(comment.parent().map(CommentId::as_uuid)),
        body: Values::created(comment.body().to_string()),
        author: Values::created(comment.author().as_uuid()),
        origin: created_name(comment.origin()),
        created_at: Values::created(comment.created_at().unix_millis()),
    }
}

pub(super) fn encode_edited(change: &CommentEdited) -> serde_json::Result<String> {
    serde_json::to_string(&CommentTextChanges {
        body: replaced(&change.body, ToString::to_string),
        edited_at: replaced_optional(&change.edited_at, |time| time.unix_millis()),
    })
}

pub(super) fn encode_mentioned(change: &CommentMentioned) -> serde_json::Result<String> {
    serde_json::to_string(&CommentMentionChanges {
        actor: Values::created(change.actor.as_uuid()),
    })
}

pub(super) fn decode_added(stored: &StoredData) -> Result<EventData, FormatError> {
    Ok(EventData::CommentAdded(CommentAdded {
        comment: parse::<CommentChanges>(stored)?.read(stored.subject, None)?,
        lane: only_lane(stored)?,
    }))
}

pub(super) fn decode_asked(stored: &StoredData) -> Result<EventData, FormatError> {
    let QuestionChanges {
        comment,
        asked_actor,
        session,
        state,
    } = parse(stored)?;
    let question = Question {
        asked: asked_actor.read("asked_actor", |id| Some(ActorId::new(id)))?,
        session: read_optional_text(session, "session")?,
        state: read_name(state, "state")?,
        last_reply: None,
        answer: None,
    };

    Ok(EventData::QuestionAsked(QuestionAsked {
        question: comment.read(stored.subject, Some(question))?,
        lane: only_lane(stored)?,
    }))
}

pub(super) fn decode_replied(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: ReplyChanges = parse(stored)?;

    Ok(EventData::QuestionReplied(QuestionReplied {
        question: CommentId::new(stored.subject),
        lane: only_lane(stored)?,
        last_reply: changes
            .last_reply
            .read_both_optional("last_reply", |id| Some(CommentId::new(id)))?,
    }))
}

pub(super) fn decode_answered(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: AnswerChanges = parse(stored)?;

    Ok(EventData::QuestionAnswered(QuestionAnswered {
        question: CommentId::new(stored.subject),
        lane: only_lane(stored)?,
        answer: changes
            .answer
            .read_both_optional("answer", |id| Some(CommentId::new(id)))?,
    }))
}

pub(super) fn decode_withdrawn(stored: &StoredData) -> Result<EventData, FormatError> {
    Ok(EventData::QuestionWithdrawn(QuestionWithdrawn {
        question: CommentId::new(stored.subject),
        lane: only_lane(stored)?,
    }))
}

impl CommentChanges {
    fn read(self, id: Uuid, question: Option<Question>) -> Result<Comment, FormatError> {
        Ok(Comment::from_stored(StoredComment {
            id: CommentId::new(id),
            task: self.task.read("task", |id| Some(TaskId::new(id)))?,
            parent: self.parent.new.map(CommentId::new),
            body: self.body.read("body", |text| LongText::new(text).ok())?,
            author: self.author.read("author", |id| Some(ActorId::new(id)))?,
            origin: read_name(self.origin, "origin")?,
            created_at: self.created_at.read("created_at", |millis| {
                Some(Timestamp::from_unix_millis(millis))
            })?,
            edited_at: None,
            question,
        }))
    }
}

pub(super) fn decode_edited(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: CommentTextChanges = parse(stored)?;

    Ok(EventData::CommentEdited(CommentEdited {
        comment: CommentId::new(stored.subject),
        lane: only_lane(stored)?,
        body: changes
            .body
            .read_both("body", |text| LongText::new(text).ok())?,
        edited_at: changes
            .edited_at
            .read_both_optional("edited_at", |millis| {
                Some(Timestamp::from_unix_millis(millis))
            })?,
    }))
}

pub(super) fn decode_mentioned(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: CommentMentionChanges = parse(stored)?;

    Ok(EventData::CommentMentioned(CommentMentioned {
        comment: CommentId::new(stored.subject),
        lane: only_lane(stored)?,
        actor: changes.actor.read("actor", |id| Some(ActorId::new(id)))?,
    }))
}
