//! The format of the events of a comment.

use serde::{Deserialize, Serialize};
use trasker_domain::{
    ActorId, CommentId, LongText, TaskId, Timestamp,
    collaboration::{Comment, StoredComment},
    events::{CommentAdded, CommentEdited, CommentMentioned, EventData},
};
use uuid::Uuid;

use super::{
    FormatError, StoredData, Values, created_name, only_lane, parse, read_name, replaced,
    replaced_optional,
};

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

pub(super) fn encode_added(change: &CommentAdded) -> serde_json::Result<String> {
    let comment = &change.comment;

    serde_json::to_string(&CommentChanges {
        task: Values::created(comment.task().as_uuid()),
        parent: Values::created_optional(comment.parent().map(CommentId::as_uuid)),
        body: Values::created(comment.body().to_string()),
        author: Values::created(comment.author().as_uuid()),
        origin: created_name(comment.origin()),
        created_at: Values::created(comment.created_at().unix_millis()),
    })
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
    let changes: CommentChanges = parse(stored)?;

    Ok(EventData::CommentAdded(CommentAdded {
        comment: Comment::from_stored(StoredComment {
            id: CommentId::new(stored.subject),
            task: changes.task.read("task", |id| Some(TaskId::new(id)))?,
            parent: changes.parent.new.map(CommentId::new),
            body: changes.body.read("body", |text| LongText::new(text).ok())?,
            author: changes.author.read("author", |id| Some(ActorId::new(id)))?,
            origin: read_name(changes.origin, "origin")?,
            created_at: changes.created_at.read("created_at", |millis| {
                Some(Timestamp::from_unix_millis(millis))
            })?,
            edited_at: None,
        }),
        lane: only_lane(stored)?,
    }))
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
