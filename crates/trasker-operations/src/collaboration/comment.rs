use serde_json::json;
use trasker_domain::{
    Changed, CommentId, LongText, TaskId, Timestamp,
    access::{Guarded, Origin},
    collaboration::{Comment, EditError, NewComment, OldAnswer},
    work::{Task, TaskKey},
};
use trasker_protocol::{
    self as protocol, CommentQuestion, CommentedTask, LinkedActor, ObjectId, Page,
};

use super::question::{answer_error, reply_state};
use crate::{
    Answer, Context, OperationError, PageRequest, Sender, TaskReference,
    access::{reply_origin, requested_origin},
    caller::{Caller, Permit},
    fields::{Fields, FromFields},
    page::ListIdentity,
    reply::Reply,
    store::{Change, Changes, CommentSelection, ListedComment, Reader, StoreError},
    work::{add_mentions, follow_mentions, time_text},
};

/// The checked form of [`protocol::AddComment`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct AddComment {
    pub task: TaskReference,
    pub body: LongText,
    pub origin: Option<Origin>,
}

impl FromFields for AddComment {
    type Call = protocol::AddComment;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let task = fields.required("task", TaskReference::of_task);
        let body = fields.required("body", LongText::new);
        let origin = fields.one_of("origin");

        Some(Self {
            task: task?,
            body: body?,
            origin: origin?.map(requested_origin),
        })
    }
}

/// Adds a top-level comment to a task.
pub fn add_comment(
    context: Context<'_>,
    sender: &Sender,
    request: AddComment,
) -> Answer<protocol::Comment> {
    context.command(sender, request, |reader, caller, request| {
        let AddComment { task, body, origin } = request;
        let (task, permit) = caller.task(reader, &task)?;
        let comment = RequestedComment {
            reply_to: None,
            body,
            origin,
            accept: None,
        };

        add(context, reader, caller, &permit, &task.task, comment)
    })
}

/// The checked form of [`protocol::ReplyToComment`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ReplyToComment {
    pub comment: CommentId,
    pub body: LongText,
    pub origin: Option<Origin>,
}

impl FromFields for ReplyToComment {
    type Call = protocol::ReplyToComment;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let comment = fields.identifier("comment", CommentId::new);
        let body = fields.required("body", LongText::new);
        let origin = fields.one_of("origin");

        Some(Self {
            comment: comment?,
            body: body?,
            origin: origin?.map(requested_origin),
        })
    }
}

/// Adds a comment below a different one.
pub fn reply_to_comment(
    context: Context<'_>,
    sender: &Sender,
    request: ReplyToComment,
) -> Answer<protocol::Comment> {
    context.command(sender, request, |reader, caller, request| {
        let ReplyToComment {
            comment,
            body,
            origin,
        } = request;
        let (other, task, permit) = caller.comment(reader, comment)?;

        let comment = RequestedComment {
            reply_to: Some(&other),
            body,
            origin,
            accept: None,
        };

        add(context, reader, caller, &permit, &task.task, comment)
    })
}

/// What the caller gives for a new comment.
pub(super) struct RequestedComment<'a> {
    pub(super) reply_to: Option<&'a Comment>,
    pub(super) body: LongText,
    pub(super) origin: Option<Origin>,
    /// Makes the comment the answer of the question above it.
    pub(super) accept: Option<OldAnswer>,
}

/// Adds a comment to a task. If this answers a question, the question records it.
pub(super) fn add(
    context: Context<'_>,
    reader: &dyn Reader,
    caller: &Caller,
    permit: &Permit<'_>,
    task: &Task,
    requested: RequestedComment<'_>,
) -> Result<(Changes, CommentId), OperationError> {
    let RequestedComment {
        reply_to,
        body,
        origin,
        accept,
    } = requested;
    let id = CommentId::new(context.ids.next());
    let comment = Comment::add(NewComment {
        id,
        task,
        reply_to,
        body,
        author: caller.actor(),
        origin: caller.origin.of_new_object(origin),
        created_at: caller.now,
    });
    let question = match parent_of(reader, comment.object())? {
        Some(parent) => parent.record_reply(comment.object(), task.lane())?,
        None => None,
    };
    let answered = match (&question, accept) {
        (Some(question), Some(old_answer)) => Some(
            question
                .object()
                .accept(comment.object(), caller.actor(), old_answer, task.lane())
                .map_err(|error| answer_error(error, question.object(), id))?,
        ),
        _ => None,
    };
    let mut changes = with_mentions(context, reader, caller, permit, task, comment)?;

    // The question points to the reply, so the store needs the reply first.
    for question in [question, answered].into_iter().flatten() {
        changes.add(context.ids, Change::Comment(question));
    }

    Ok((changes, id))
}

/// The top-level comment that a reply belongs to.
fn parent_of(reader: &dyn Reader, reply: &Comment) -> Result<Option<Comment>, StoreError> {
    let Some(parent) = reply.parent() else {
        return Ok(None);
    };

    Ok(reader.comment(parent)?.map(|listed| listed.comment))
}

/// The changes for a new comment and for what its text mentions.
pub(super) fn with_mentions(
    context: Context<'_>,
    reader: &dyn Reader,
    caller: &Caller,
    permit: &Permit<'_>,
    task: &Task,
    comment: Changed<Comment>,
) -> Result<Changes, StoreError> {
    let comment = mention_actors(reader, comment, None, task)?;
    let keys = comment.object().mentioned_keys();
    let mut changes = permit.changes();

    changes.add(context.ids, Change::Comment(comment));
    add_mentions(context, reader, caller, task, &keys, &mut changes)?;

    Ok(changes)
}

/// The checked form of [`protocol::EditComment`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct EditComment {
    pub comment: CommentId,
    pub body: LongText,
}

impl FromFields for EditComment {
    type Call = protocol::EditComment;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let comment = fields.identifier("comment", CommentId::new);
        let body = fields.required("body", LongText::new);

        Some(Self {
            comment: comment?,
            body: body?,
        })
    }
}

/// Replaces the text of a comment of the caller.
pub fn edit_comment(
    context: Context<'_>,
    sender: &Sender,
    request: EditComment,
) -> Answer<protocol::Comment> {
    context.command(sender, request, |reader, caller, request| {
        let (comment, task, permit) = caller.comment(reader, request.comment)?;
        let edited = comment
            .edit(
                caller.actor(),
                request.body,
                parent_of(reader, &comment)?.as_ref(),
                task.task.lane(),
                caller.now,
            )
            .map_err(|error| match error {
                EditError::NotAuthor => OperationError::NotAuthor(comment.id()),
                EditError::AcceptedAnswer(question) => OperationError::AnswerAccepted {
                    question,
                    answer: comment.id(),
                },
                EditError::Closed(closed) => closed.into(),
            })?;
        let edited = mention_actors(reader, edited, Some(&comment), &task.task)?;
        let body_changes = edited.object().body() != comment.body();
        let keys = edited.object().mentioned_keys();
        let mut changes = permit.changes();

        changes.add(context.ids, Change::Comment(edited));

        if body_changes {
            let mut other_keys = task.task.mentioned_keys();

            other_keys.extend(keys_in_comments(
                reader,
                task.task.id(),
                Some(comment.id()),
            )?);
            follow_mentions(
                context,
                reader,
                caller,
                &task.task,
                &keys,
                &other_keys,
                &mut changes,
            )?;
        }

        Ok((changes, comment.id()))
    })
}

/// Adds the events for the actors that the text newly mentions. An unknown handle
/// is only text. `before` is the comment before an edit.
fn mention_actors(
    reader: &dyn Reader,
    comment: Changed<Comment>,
    before: Option<&Comment>,
    task: &Task,
) -> Result<Changed<Comment>, StoreError> {
    let actors = reader.actors_by_handles(&comment.object().new_handles(before))?;

    Ok(comment.mention(&actors, task.lane()))
}

/// The keys of the tasks that the saved comments of a task mention. `except` is a
/// comment whose saved text is old.
pub(crate) fn keys_in_comments(
    reader: &dyn Reader,
    task: TaskId,
    except: Option<CommentId>,
) -> Result<Vec<TaskKey>, StoreError> {
    let comments = reader.comments(&CommentSelection {
        task,
        after: None,
        limit: u32::MAX,
    })?;

    Ok(comments
        .iter()
        .filter(|listed| Some(listed.comment.id()) != except)
        .flat_map(|listed| listed.comment.mentioned_keys())
        .collect())
}

/// The checked form of [`protocol::ListComments`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ListComments {
    pub task: TaskReference,
    pub page: PageRequest,
}

impl FromFields for ListComments {
    type Call = protocol::ListComments;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let task = fields.required("task", TaskReference::of_task);
        let page = PageRequest::from_fields(fields);

        Some(Self {
            task: task?,
            page: page?,
        })
    }
}

/// Lists the comments of a task and their replies, from the oldest to the
/// newest.
pub fn list_comments(
    context: Context<'_>,
    sender: &Sender,
    request: ListComments,
) -> Answer<Page<protocol::Comment>> {
    context.query(sender, request, |reader, caller, request| {
        let ListComments { task, page } = request;
        let (task, _permit) = caller.task(reader, &task)?;
        let task = task.task.id();
        let list = ListIdentity::new(caller.operation, &json!({"task": task.to_string()}));
        let after = page
            .after(&list)?
            .map(|(time, id)| (Timestamp::from_unix_millis(time), CommentId::new(id)));
        let comments = reader.comments(&CommentSelection {
            task,
            after,
            limit: page.rows_to_load(),
        })?;
        let Page { items, next_cursor } =
            page.page(list, comments, |ListedComment { comment, .. }| {
                (comment.created_at().unix_millis(), comment.id().as_uuid())
            });
        let items: Result<_, StoreError> = items.iter().map(reply).collect();

        Ok(Page {
            items: items?,
            next_cursor,
        })
    })
}

impl Reply for protocol::Comment {
    type Id = CommentId;

    const OBJECT: &'static str = "comment";

    fn read(
        reader: &dyn Reader,
        caller: &Caller,
        id: CommentId,
    ) -> Result<Option<Self>, StoreError> {
        visible_comment(reader, caller, id)?
            .as_ref()
            .map(reply)
            .transpose()
    }
}

/// The comment, if the caller can read its task now.
pub(super) fn visible_comment(
    reader: &dyn Reader,
    caller: &Caller,
    id: CommentId,
) -> Result<Option<ListedComment>, StoreError> {
    let Some(listed) = reader.comment(id)? else {
        return Ok(None);
    };
    let is_visible = reader
        .task(listed.comment.task())?
        .is_some_and(|task| task.is_visible(&caller.access));

    Ok(is_visible.then_some(listed))
}

pub(crate) fn reply(listed: &ListedComment) -> Result<protocol::Comment, StoreError> {
    let ListedComment {
        comment,
        author,
        asked,
        ..
    } = listed;

    Ok(protocol::Comment {
        id: comment.id().as_uuid(),
        task: commented_task(listed),
        parent: comment.parent().map(|parent| ObjectId {
            id: parent.as_uuid(),
        }),
        body: comment.body().to_string(),
        author: LinkedActor {
            id: comment.author().as_uuid(),
            handle: author.to_string(),
        },
        origin: reply_origin(comment.origin()),
        created_at: time_text(comment.created_at())?,
        edited_at: comment.edited_at().map(time_text).transpose()?,
        question: comment
            .question()
            .zip(asked.as_ref())
            .map(|(question, handle)| CommentQuestion {
                asked_actor: LinkedActor {
                    id: question.asked.as_uuid(),
                    handle: handle.to_string(),
                },
                state: reply_state(question.state),
            }),
    })
}

pub(super) fn commented_task(listed: &ListedComment) -> CommentedTask {
    CommentedTask {
        id: listed.comment.task().as_uuid(),
        key: listed.task.to_string(),
    }
}
