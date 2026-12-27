//! The query that shows an actor what waits for it, who holds which task, and
//! what changed. It calculates everything for each request.

use trasker_domain::{
    LaneId, Name,
    access::{Handle, Level},
    collaboration::{Comment, QuestionState},
    flow::StatusType,
    work::{TaskFilter, TaskWait},
};
use trasker_protocol::{
    self as protocol, Attention, AttentionReason, AttentionRow, MAX_MENTIONS, MentionPart,
    QuestionRow, Summary, SummaryPart, TaskRow,
};

use crate::{
    Answer, Context, OperationError, Sender,
    caller::Caller,
    collaboration::{comment_reply, question_row},
    events::recent_changes,
    fields::{Fields, FromFields},
    store::{
        ListedComment, MentionSelection, QuestionWaitSelection, Reader, StoreError, WaitSelection,
        WaitingMention, WaitingQuestion, WaitingTask,
    },
    work::{task_row, time_text},
};

/// The maximum number of rows in each part.
const MAX_ROWS: usize = 20;

/// One more, which shows that there are others.
#[expect(clippy::cast_possible_truncation, reason = "the number is small")]
const ROWS_TO_LOAD: u32 = MAX_ROWS as u32 + 1;

/// The maximum number of mentions, if the caller does not give a different one.
const USUAL_MENTIONS: u32 = 20;

/// The checked form of [`protocol::ShowSummary`].
#[derive(Clone, Debug, Default)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ShowSummary {
    pub session: Option<Name>,
    pub mentions: Option<u32>,
}

impl FromFields for ShowSummary {
    type Call = protocol::ShowSummary;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let session = fields.optional("session", Name::new);
        let mentions = fields.number("mentions", 0..=MAX_MENTIONS);

        Some(Self {
            session: session?,
            mentions: mentions?,
        })
    }
}

/// Shows what an actor must know when it starts to work.
pub fn show_summary(
    context: Context<'_>,
    sender: &Sender,
    request: ShowSummary,
) -> Answer<Summary> {
    context.query(sender, request, |reader, caller, request| {
        let session = request.session.as_ref();
        let lanes = caller.readable_lanes(reader)?;
        // Each other lane refuses the command that resolves a question or a mention.
        let comment_lanes = caller.usable_lanes(reader, Level::Comment)?;
        let caller_actor = reader
            .actor(caller.actor())?
            .ok_or_else(|| StoreError::Damaged("the caller is missing".to_owned()))?;
        let handle = caller_actor.handle();
        let attention = Attention {
            questions: questions(reader, caller, &comment_lanes, session)?,
            reserved_tasks: attention_tasks(reader, caller, &lanes, handle, &RESERVED)?,
            reviews: attention_tasks(reader, caller, &lanes, handle, &REVIEW)?,
            mentions: mentions(
                reader,
                caller,
                &comment_lanes,
                request.mentions.unwrap_or(USUAL_MENTIONS),
            )?,
        };

        Ok(Summary {
            attention,
            held_tasks: held_tasks(reader, caller, &lanes, handle, session)?,
            recent_changes: part(
                recent_changes(reader, caller, ROWS_TO_LOAD)?,
                "trasker event list --newest-first".to_owned(),
                Ok,
            )?,
        })
    })
}

/// Keeps the first rows. `all` is the command that lists the others too.
fn part<T, Row>(
    mut found: Vec<T>,
    all: String,
    row: impl FnMut(T) -> Result<Row, StoreError>,
) -> Result<SummaryPart<Row>, StoreError> {
    let has_more = found.len() > MAX_ROWS;

    found.truncate(MAX_ROWS);

    let items: Result<_, _> = found.into_iter().map(row).collect();

    Ok(SummaryPart {
        items: items?,
        more: has_more.then_some(all),
    })
}

fn questions(
    reader: &dyn Reader,
    caller: &Caller,
    lanes: &[LaneId],
    session: Option<&Name>,
) -> Result<SummaryPart<AttentionRow<QuestionRow>>, OperationError> {
    let found = reader.waiting_questions(&QuestionWaitSelection {
        actor: caller.actor(),
        lanes,
        session,
        limit: ROWS_TO_LOAD,
    })?;

    Ok(part(
        found,
        "trasker question list --my-turn".to_owned(),
        |WaitingQuestion { question, since }| {
            let row = question_row(caller, &question)?.ok_or_else(|| {
                StoreError::Damaged(format!("{} is not a question", question.comment.id()))
            })?;
            // The asker ends its question, and the asked actor replies to it.
            let command = match &row.last_reply {
                Some(reply) if row.author.id == caller.actor().as_uuid() => {
                    format!("trasker question accept {} {}", row.id, reply.id)
                }
                _ => format!("trasker question reply {} \"<your reply>\"", row.id),
            };

            Ok(AttentionRow {
                object: row,
                reason: AttentionReason::YourTurn,
                waiting_since: time_text(since)?,
                command,
            })
        },
    )?)
}

/// A group of the attention list that has tasks.
struct TaskGroup {
    wait: TaskWait,
    reason: AttentionReason,
    /// The flag of `task list` that selects the same tasks of all actors.
    flag: &'static str,
}

const RESERVED: TaskGroup = TaskGroup {
    wait: TaskWait::Reserved,
    reason: AttentionReason::ReservedForYou,
    flag: "--ready",
};

const REVIEW: TaskGroup = TaskGroup {
    wait: TaskWait::Review,
    reason: AttentionReason::ReviewAssignedToYou,
    flag: "--waits-for-review",
};

fn attention_tasks(
    reader: &dyn Reader,
    caller: &Caller,
    lanes: &[LaneId],
    handle: &Handle,
    group: &TaskGroup,
) -> Result<SummaryPart<AttentionRow<TaskRow>>, StoreError> {
    let TaskGroup { wait, reason, flag } = *group;
    let actor = caller.actor();
    let found = reader.waiting_tasks(&WaitSelection {
        wait,
        lanes,
        filter: &TaskFilter {
            assignees: vec![actor],
            is_ready: (wait == TaskWait::Reserved).then_some((actor, true)),
            waits_for_review: (wait == TaskWait::Review).then_some(true),
            ..TaskFilter::default()
        },
        limit: ROWS_TO_LOAD,
    })?;

    part(
        found,
        format!("trasker task list --all-lanes {flag} --assignee {handle}"),
        |WaitingTask { task, since }| {
            Ok(AttentionRow {
                command: format!("trasker task take {}", task.key),
                object: task_row(caller, &task)?,
                reason,
                waiting_since: time_text(since)?,
            })
        },
    )
}

fn mentions(
    reader: &dyn Reader,
    caller: &Caller,
    lanes: &[LaneId],
    limit: u32,
) -> Result<MentionPart, StoreError> {
    let found = reader.waiting_mentions(&MentionSelection {
        actor: caller.actor(),
        lanes,
        limit,
    })?;
    let items: Result<_, StoreError> = found
        .into_iter()
        .map(|WaitingMention { comment, since }| {
            Ok(AttentionRow {
                command: answer_to(reader, &comment)?,
                object: comment_reply(&comment)?,
                reason: AttentionReason::MentionedYou,
                waiting_since: time_text(since)?,
            })
        })
        .collect();

    Ok(MentionPart { items: items? })
}

/// The command that writes back to the author of a comment. A withdrawn question
/// accepts no reply, also not below one of its replies.
fn answer_to(reader: &dyn Reader, listed: &ListedComment) -> Result<String, StoreError> {
    let is_withdrawn = |comment: &Comment| {
        comment
            .question()
            .is_some_and(|question| question.state == QuestionState::Withdrawn)
    };
    let ListedComment { comment, task, .. } = listed;
    let accepts_no_reply = match comment.parent() {
        Some(parent) => reader
            .comment(parent)?
            .is_some_and(|parent| is_withdrawn(&parent.comment)),
        None => is_withdrawn(comment),
    };

    Ok(if accepts_no_reply {
        format!("trasker comment add {task} \"<your comment>\"")
    } else {
        format!("trasker comment reply {} \"<your reply>\"", comment.id())
    })
}

fn held_tasks(
    reader: &dyn Reader,
    caller: &Caller,
    lanes: &[LaneId],
    handle: &Handle,
    session: Option<&Name>,
) -> Result<SummaryPart<TaskRow>, StoreError> {
    let mut filter = TaskFilter {
        // A closed task has no holder, so the store does not read these.
        status_types: StatusType::ALL
            .into_iter()
            .filter(|status_type| !status_type.is_closed())
            .collect(),
        is_held: Some(true),
        ..TaskFilter::default()
    };
    let mut all = "trasker task list --all-lanes --held".to_owned();

    if let Some(session) = session {
        filter.assignees.push(caller.actor());
        filter.sessions.push(session.clone());
        all = format!(
            "{all} --assignee {handle} --assignee-session={}",
            quoted(session.as_str())
        );
    }

    let found = reader.waiting_tasks(&WaitSelection {
        wait: TaskWait::Held,
        lanes,
        filter: &filter,
        limit: ROWS_TO_LOAD,
    })?;

    part(found, all, |waiting| task_row(caller, &waiting.task))
}

/// Writes a text as one word of a shell.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}
