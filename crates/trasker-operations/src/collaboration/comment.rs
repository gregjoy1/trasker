use serde_json::json;
use trasker_domain::{
    CommentId, LongText, Timestamp,
    access::{Guarded, Origin},
    collaboration::{Comment, NewComment},
    work::Task,
};
use trasker_protocol::{self as protocol, CommentedTask, LinkedActor, ObjectId, Page};

use crate::{
    Answer, Context, OperationError, PageRequest, Sender, TaskReference,
    access::{reply_origin, requested_origin},
    caller::{Caller, Permit},
    fields::{Fields, FromFields},
    page::ListIdentity,
    reply::Reply,
    store::{Change, Changes, CommentSelection, ListedComment, Reader, StoreError},
    work::time_text,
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

        Ok(add(
            context, caller, &permit, &task.task, None, body, origin,
        ))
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

        Ok(add(
            context,
            caller,
            &permit,
            &task.task,
            Some(&other),
            body,
            origin,
        ))
    })
}

fn add(
    context: Context<'_>,
    caller: &Caller,
    permit: &Permit<'_>,
    task: &Task,
    reply_to: Option<&Comment>,
    body: LongText,
    origin: Option<Origin>,
) -> (Changes, CommentId) {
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
    let mut changes = permit.changes();

    changes.add(context.ids, Change::Comment(comment));

    (changes, id)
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
            .edit(caller.actor(), request.body, task.task.lane(), caller.now)
            .map_err(|_| OperationError::NotAuthor(comment.id()))?;
        let mut changes = permit.changes();

        changes.add(context.ids, Change::Comment(edited));

        Ok((changes, comment.id()))
    })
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
        let task = task.task;
        let list = ListIdentity::new(caller.operation, &json!({"task": task.id().to_string()}));
        let after = page
            .after(&list)?
            .map(|(time, id)| (Timestamp::from_unix_millis(time), CommentId::new(id)));
        let comments = reader.comments(&CommentSelection {
            task: task.id(),
            after,
            limit: page.rows_to_load(),
        })?;
        let Page { items, next_cursor } =
            page.page(list, comments, |ListedComment { comment, .. }| {
                (comment.created_at().unix_millis(), comment.id().as_uuid())
            });
        let items: Result<_, StoreError> = items.iter().map(|row| reply(row, &task)).collect();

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
        let Some(listed) = reader.comment(id)? else {
            return Ok(None);
        };

        reader
            .task(listed.comment.task())?
            .filter(|task| task.is_visible(&caller.access))
            .map(|task| reply(&listed, &task.task))
            .transpose()
    }
}

fn reply(listed: &ListedComment, task: &Task) -> Result<protocol::Comment, StoreError> {
    let ListedComment { comment, author } = listed;

    Ok(protocol::Comment {
        id: comment.id().as_uuid(),
        task: CommentedTask {
            id: task.id().as_uuid(),
            key: task.key().to_string(),
        },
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
    })
}
