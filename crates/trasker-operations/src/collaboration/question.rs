use serde_json::Map;
use trasker_domain::{
    CommentId, LongText, Name, TaskId, Timestamp,
    access::{Access, Guarded, Level, Origin},
    collaboration::{
        AnswerError, AskError, Comment, LastReply, NewArtifactParent, NewQuestion, OldAnswer,
        QuestionState, WithdrawError,
    },
    work::TaskKey,
};
use trasker_protocol::{self as protocol, LinkedActor, ObjectId, Page, QuestionRow};

use super::{
    ambiguous::AmbiguousQuestions,
    artifact::{RequestedArtifact, add_artifacts},
    comment::{RequestedComment, add, commented_task, reply as comment_reply, with_mentions},
};
use crate::{
    ActorReference, Answer, Context, OperationError, PageRequest, QuestionReference, Sender,
    TaskReference,
    access::{find_actor, reply_origin, requested_origin},
    caller::Caller,
    fields::{Fields, FromFields, Problem},
    page::ListIdentity,
    reply::Reply,
    store::{Change, ListedComment, QuestionSelection, Reader, StoreError},
    work::{needs_admin, time_text},
};

/// The checked form of [`protocol::AskQuestion`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct AskQuestion {
    pub task: TaskReference,
    pub asked_actor: ActorReference,
    pub body: LongText,
    pub origin: Option<Origin>,
    pub artifacts: Vec<RequestedArtifact>,
}

impl FromFields for AskQuestion {
    type Call = protocol::AskQuestion;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let task = fields.required("task", TaskReference::of_task);
        let asked_actor = fields.required("asked_actor", ActorReference::of_actor);
        let body = fields.required("body", LongText::new);
        let origin = fields.one_of("origin");
        let artifacts = RequestedArtifact::all_of_new_object(fields);

        Some(Self {
            task: task?,
            asked_actor: asked_actor?,
            body: body?,
            origin: origin?.map(requested_origin),
            artifacts: artifacts?,
        })
    }
}

/// Adds a question to one actor. A question needs only `comment`, but its artifacts
/// need the same level as `artifact add`.
pub fn ask_question(
    context: Context<'_>,
    sender: &Sender,
    request: AskQuestion,
) -> Answer<protocol::Question> {
    context.command(sender, request, |reader, caller, request| {
        let AskQuestion {
            task,
            asked_actor,
            body,
            origin,
            artifacts,
        } = request;
        let (task, permit) = caller.task(reader, &task)?;

        if !artifacts.is_empty() {
            let _permit = caller.check_level(reader, Level::Work, task.scope())?;
        }

        let asked = find_actor(reader, &asked_actor)?;
        let id = CommentId::new(context.ids.next());
        let question = Comment::ask(NewQuestion {
            id,
            task: &task.task,
            body,
            author: caller.actor(),
            asked: &asked,
            asked_access: &Access::new(reader.grants(asked.id())?),
            session: caller.session().cloned(),
            origin: caller.origin.of_new_object(origin),
            created_at: caller.now,
        })
        .map_err(|error| match error {
            AskError::ToSelf => OperationError::QuestionToSelf,
            AskError::ActorLacksAccess => {
                OperationError::actor_lacks_access(&asked, Level::Comment, task.task.key().lane())
            }
        })?;
        let new_question = question.object().clone();
        let mut changes = with_mentions(context, reader, caller, &permit, &task.task, question)?;

        add_artifacts(
            context,
            caller,
            NewArtifactParent::Comment(&new_question, &task.task),
            new_question.origin(),
            artifacts,
            &mut changes,
        )?;

        Ok((changes, id))
    })
}

/// The checked form of [`protocol::ReplyToQuestion`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ReplyToQuestion {
    pub question: QuestionReference,
    pub body: LongText,
    pub origin: Option<Origin>,
    /// Makes the reply the answer.
    pub accept: Option<OldAnswer>,
}

impl FromFields for ReplyToQuestion {
    type Call = protocol::ReplyToQuestion;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let question = fields.required("question", QuestionReference::of_question);
        let body = fields.required("body", LongText::new);
        let origin = fields.one_of("origin");
        let accept = fields.choice("accept");
        let old_answer = old_answer(fields);

        if accept == Some(false) && old_answer == Some(OldAnswer::Replace) {
            fields.refuse(
                "replace",
                Problem::new("needs accept, because only an accepted reply replaces the answer"),
            );
        }

        Some(Self {
            question: question?,
            body: body?,
            origin: origin?.map(requested_origin),
            accept: accept?.then_some(old_answer?),
        })
    }
}

/// What a request with `replace` does with the answer that the question has.
fn old_answer(fields: &mut Fields) -> Option<OldAnswer> {
    fields.choice("replace").map(|replace| {
        if replace {
            OldAnswer::Replace
        } else {
            OldAnswer::Keep
        }
    })
}

/// Adds a comment below a question. It can also become the answer.
pub fn reply_to_question(
    context: Context<'_>,
    sender: &Sender,
    request: ReplyToQuestion,
) -> Answer<protocol::Question> {
    context.command(sender, request, |reader, caller, request| {
        let ReplyToQuestion {
            question,
            body,
            origin,
            accept,
        } = request;
        let question = match question {
            QuestionReference::Id(id) => id,
            QuestionReference::Name(task) => only_question(reader, caller, task)?,
        };
        let (question, task, permit) = caller.question(reader, question)?;
        let comment = RequestedComment {
            reply_to: Some(&question),
            body,
            origin,
            accept,
        };
        let (changes, _) = add(context, reader, caller, &permit, &task.task, comment)?;

        Ok((changes, question.id()))
    })
}

/// Finds the only open question to or from the caller on a task. It never selects
/// between two, because a reply to the wrong one would look correct.
fn only_question(
    reader: &dyn Reader,
    caller: &Caller,
    task: TaskKey,
) -> Result<CommentId, OperationError> {
    let (saved, _permit) = caller.task(reader, &TaskReference::Name(task))?;
    let questions = reader.questions(&QuestionSelection {
        actor: caller.actor(),
        readable_lanes: &caller.readable_lanes(reader)?,
        task: Some(saved.task.id()),
        my_turn: false,
        session: None,
        after: None,
        limit: u32::MAX,
    })?;

    if let [only] = questions.as_slice() {
        return Ok(only.comment.id());
    }

    let ambiguous = AmbiguousQuestions::new(saved.task.key().clone(), &questions);

    Err(OperationError::QuestionAmbiguous(Box::new(ambiguous)))
}

/// The checked form of [`protocol::AcceptReply`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct AcceptReply {
    pub question: CommentId,
    pub reply: CommentId,
    pub old_answer: OldAnswer,
}

impl FromFields for AcceptReply {
    type Call = protocol::AcceptReply;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let question = question_id(fields);
        let reply = fields.identifier("reply", CommentId::new);
        let old_answer = old_answer(fields);

        Some(Self {
            question: question?,
            reply: reply?,
            old_answer: old_answer?,
        })
    }
}

/// Makes a reply the answer of its question.
pub fn accept_reply(
    context: Context<'_>,
    sender: &Sender,
    request: AcceptReply,
) -> Answer<protocol::Question> {
    context.command(sender, request, |reader, caller, request| {
        let AcceptReply {
            question,
            reply,
            old_answer,
        } = request;
        let (question, task, permit) = caller.question(reader, question)?;
        let accepted = reader.comment(reply)?.ok_or_else(|| missing_reply(reply))?;
        let answered = question
            .accept(
                &accepted.comment,
                caller.actor(),
                old_answer,
                task.task.lane(),
            )
            .map_err(|error| answer_error(error, &question, reply))?;
        let mut changes = permit.changes();

        changes.add(context.ids, Change::Comment(answered));

        Ok((changes, question.id()))
    })
}

/// The checked form of [`protocol::WithdrawQuestion`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct WithdrawQuestion {
    pub question: CommentId,
}

impl FromFields for WithdrawQuestion {
    type Call = protocol::WithdrawQuestion;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            question: question_id(fields)?,
        })
    }
}

/// Ends an open question without an answer.
pub fn withdraw_question(
    context: Context<'_>,
    sender: &Sender,
    request: WithdrawQuestion,
) -> Answer<protocol::Question> {
    context.command(sender, request, |reader, caller, request| {
        let (question, task, permit) = caller.question(reader, request.question)?;

        let lane = task.task.lane();
        let withdrawn = question
            .withdraw(caller.actor(), &caller.access, lane)
            .map_err(|error| match error {
                WithdrawError::NeedsAdmin => needs_admin(reader, lane),
                WithdrawError::Closed(closed) => closed.into(),
            })?;
        let mut changes = permit.changes();

        changes.add(context.ids, Change::Comment(withdrawn));

        Ok((changes, question.id()))
    })
}

pub(super) fn answer_error(
    error: AnswerError,
    question: &Comment,
    reply: CommentId,
) -> OperationError {
    match error {
        AnswerError::OtherActor => OperationError::QuestionOfOthers(question.id()),
        AnswerError::NotReply => missing_reply(reply),
        AnswerError::Closed(closed) => closed.into(),
    }
}

/// A comment elsewhere gives the same error as a missing one, because the caller
/// perhaps cannot read it.
fn missing_reply(reply: CommentId) -> OperationError {
    OperationError::NotFound {
        object: "reply",
        name: reply.to_string(),
    }
}

/// The checked form of [`protocol::ShowQuestion`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ShowQuestion {
    pub question: CommentId,
}

impl FromFields for ShowQuestion {
    type Call = protocol::ShowQuestion;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            question: question_id(fields)?,
        })
    }
}

fn question_id(fields: &mut Fields) -> Option<CommentId> {
    fields.identifier("question", CommentId::new)
}

/// Reads one question with its replies.
pub fn show_question(
    context: Context<'_>,
    sender: &Sender,
    request: ShowQuestion,
) -> Answer<protocol::Question> {
    context.query(sender, request, |reader, caller, request| {
        let (question, _task, _permit) = caller.question(reader, request.question)?;
        let shown = protocol::Question::read(reader, caller, question.id())?;

        shown.ok_or_else(|| OperationError::NotFound {
            object: protocol::Question::OBJECT,
            name: question.id().to_string(),
        })
    })
}

impl Reply for protocol::Question {
    type Id = CommentId;

    const OBJECT: &'static str = "question";

    fn read(
        reader: &dyn Reader,
        caller: &Caller,
        id: CommentId,
    ) -> Result<Option<Self>, StoreError> {
        let Some(listed) = super::comment::visible_comment(reader, caller, id)? else {
            return Ok(None);
        };
        let Some(row) = question_row(caller, &listed)? else {
            return Ok(None);
        };
        let replies: Result<_, _> = reader.replies(id)?.iter().map(comment_reply).collect();

        Ok(Some(Self {
            row,
            replies: replies?,
        }))
    }
}

/// The checked form of [`protocol::ListQuestions`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ListQuestions {
    pub task: Option<TaskReference>,
    pub my_turn: bool,
    pub session: Option<Name>,
    pub page: PageRequest,
}

impl FromFields for ListQuestions {
    type Call = protocol::ListQuestions;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let task = fields.optional("task", TaskReference::of_task);
        let my_turn = fields.choice("my_turn");
        let session = fields.optional("session", Name::new);
        let page = PageRequest::from_fields(fields);

        Some(Self {
            task: task?,
            my_turn: my_turn?,
            session: session?,
            page: page?,
        })
    }
}

/// Lists the open questions to and from the caller on open tasks, from the
/// oldest to the newest.
pub fn list_questions(
    context: Context<'_>,
    sender: &Sender,
    request: ListQuestions,
) -> Answer<Page<QuestionRow>> {
    context.query(sender, request, |reader, caller, request| {
        let ListQuestions {
            task,
            my_turn,
            session,
            page,
        } = request;
        let task = match task {
            Some(task) => {
                let (task, _permit) = caller.task(reader, &task)?;

                Some(task.task.id())
            }
            None => None,
        };
        let list = identity(caller, task, my_turn, session.as_ref());
        let after = page
            .after(&list)?
            .map(|(time, id)| (Timestamp::from_unix_millis(time), CommentId::new(id)));
        let questions = reader.questions(&QuestionSelection {
            actor: caller.actor(),
            readable_lanes: &caller.readable_lanes(reader)?,
            task,
            my_turn,
            session: session.as_ref(),
            after,
            limit: page.rows_to_load(),
        })?;
        let Page { items, next_cursor } =
            page.page(list, questions, |ListedComment { comment, .. }| {
                (comment.created_at().unix_millis(), comment.id().as_uuid())
            });

        Ok(Page {
            items: rows(caller, &items)?,
            next_cursor,
        })
    })
}

fn identity(
    caller: &Caller,
    task: Option<TaskId>,
    my_turn: bool,
    session: Option<&Name>,
) -> ListIdentity {
    let mut filters = Map::new();

    if let Some(task) = task {
        filters.insert("task".to_owned(), task.to_string().into());
    }

    if my_turn {
        filters.insert("my_turn".to_owned(), true.into());
    }

    if let Some(session) = session {
        filters.insert("session".to_owned(), session.as_str().into());
    }

    ListIdentity::new(caller.operation, &filters.into())
}

/// The open questions on a task that the caller can read, for the full task.
pub(crate) fn open_questions(
    reader: &dyn Reader,
    caller: &Caller,
    task: TaskId,
) -> Result<Vec<QuestionRow>, StoreError> {
    rows(caller, &reader.open_questions(task)?)
}

fn rows(caller: &Caller, questions: &[ListedComment]) -> Result<Vec<QuestionRow>, StoreError> {
    questions
        .iter()
        .filter_map(|listed| question_row(caller, listed).transpose())
        .collect()
}

/// The values of a question, or `None` for a comment that asks nothing.
pub(crate) fn question_row(
    caller: &Caller,
    listed: &ListedComment,
) -> Result<Option<QuestionRow>, StoreError> {
    let ListedComment {
        comment,
        author,
        asked,
        last_replier,
        ..
    } = listed;
    let (Some(question), Some(asked)) = (comment.question(), asked) else {
        return Ok(None);
    };
    let last_reply = question
        .last_reply
        .zip(last_replier.as_ref())
        .map(|(reply, handle)| {
            let LastReply {
                id,
                author,
                created_at,
            } = reply;

            Ok::<_, StoreError>(protocol::LastReply {
                id: id.as_uuid(),
                author: LinkedActor {
                    id: author.as_uuid(),
                    handle: handle.to_string(),
                },
                created_at: time_text(created_at)?,
            })
        })
        .transpose()?;

    Ok(Some(QuestionRow {
        id: comment.id().as_uuid(),
        task: commented_task(listed),
        state: reply_state(question.state),
        body: comment.body().to_string(),
        author: LinkedActor {
            id: comment.author().as_uuid(),
            handle: author.to_string(),
        },
        session: question.session.as_ref().map(ToString::to_string),
        asked_actor: LinkedActor {
            id: question.asked.as_uuid(),
            handle: asked.to_string(),
        },
        last_reply,
        answer: question.answer.map(|answer| ObjectId {
            id: answer.as_uuid(),
        }),
        is_my_turn: comment.is_turn_of(caller.actor()),
        origin: reply_origin(comment.origin()),
        created_at: time_text(comment.created_at())?,
        edited_at: comment.edited_at().map(time_text).transpose()?,
    }))
}

pub(super) fn reply_state(state: QuestionState) -> protocol::QuestionState {
    match state {
        QuestionState::Open => protocol::QuestionState::Open,
        QuestionState::Answered => protocol::QuestionState::Answered,
        QuestionState::Withdrawn => protocol::QuestionState::Withdrawn,
    }
}
