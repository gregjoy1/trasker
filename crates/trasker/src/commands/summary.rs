use clap::Args;
use trasker_protocol::{
    AttentionReason, AttentionRow, Comment, CommentedTask, MentionPart, Origin, QuestionRow,
    RecentChange, ShowSummary, Summary, SummaryPart, TaskRow,
};
use uuid::Uuid;

use super::{call_with, task};
use crate::{
    arguments::CommonArguments,
    configuration::MentionLimit,
    error::ClientError,
    output::Output,
    selection::Selection,
    time::{length_since, local_time},
};

#[derive(Debug, Args)]
pub(crate) struct SummaryArguments {
    /// Hide the questions that your other sessions asked, and the tasks that your
    /// session does not hold
    #[arg(long)]
    mine: bool,

    /// Show a maximum of this number of tasks that mention you, from 0 to 200.
    /// Without it, 20 [variable: `TRASKER_MENTIONS`]
    #[arg(long, value_name = "ROWS")]
    mentions: Option<MentionLimit>,
}

pub(super) fn run(
    arguments: &SummaryArguments,
    common: &CommonArguments,
    output: Output,
) -> Result<(), ClientError> {
    let selection = Selection::find(common)?;
    let session = if arguments.mine {
        let session = selection.session.clone();

        Some(session.ok_or(ClientError::SessionRequired)?)
    } else {
        None
    };

    let request = ShowSummary {
        session,
        mentions: selection.mentions(arguments.mentions)?.map(u32::from),
    };

    call_with(&selection, output, &request, text)
}

fn text(summary: &Summary) -> String {
    let Summary {
        attention,
        held_tasks,
        recent_changes,
    } = summary;
    let parts = [
        part("Questions that wait for you", &attention.questions, |row| {
            waiting(row, &question(&row.object), &who_wrote(&row.object))
        }),
        part(
            "Tasks that are reserved for you",
            &attention.reserved_tasks,
            waiting_task,
        ),
        part(
            "Tasks that wait for your review",
            &attention.reviews,
            waiting_task,
        ),
        mentions(&attention.mentions),
        part("Held tasks", held_tasks, task::row),
        part("Recent changes", recent_changes, change),
    ];

    parts.join("\n\n")
}

fn mentions(MentionPart { items }: &MentionPart) -> String {
    let rows = SummaryPart {
        items: items.clone(),
        more: None,
    };

    part("Comments that mention you", &rows, |row| {
        waiting(
            row,
            &comment(&row.object),
            &format!("{} mentions you", row.object.author.handle),
        )
    })
}

fn part<T>(title: &str, part: &SummaryPart<T>, row: impl Fn(&T) -> String) -> String {
    let SummaryPart { items, more } = part;

    if items.is_empty() {
        return format!("{title}: none");
    }

    let mut lines = vec![format!("{title}:")];

    lines.extend(items.iter().map(|item| super::indented(&row(item))));
    lines.extend(
        more.iter()
            .map(|command| format!("  There are more. List them with: {command}")),
    );

    lines.join("\n")
}

/// `reason` is a sentence without its end.
fn waiting<T>(row: &AttentionRow<T>, object: &str, reason: &str) -> String {
    format!(
        "{object}\n  Reason: {reason}. Waits for {}\n  Command: {}",
        length_since(&row.waiting_since),
        row.command
    )
}

fn waiting_task(row: &AttentionRow<TaskRow>) -> String {
    let reason = match row.reason {
        AttentionReason::YourTurn => "it is your turn",
        AttentionReason::ReservedForYou => "it is ready, and reserved for you",
        AttentionReason::ReviewAssignedToYou => "it is in review, and assigned to you",
        AttentionReason::MentionedYou => "a comment mentions you",
    };

    waiting(row, &task::row(&row.object), reason)
}

fn question(question: &QuestionRow) -> String {
    start(question.id, &question.task, &question.body, question.origin)
}

fn comment(comment: &Comment) -> String {
    start(comment.id, &comment.task, &comment.body, comment.origin)
}

/// Shows only the start of the text, because it can have 64 KB.
fn start(id: Uuid, task: &CommentedTask, body: &str, origin: Origin) -> String {
    let external = if origin == Origin::External {
        "  (external)"
    } else {
        ""
    };

    format!("{id}  {}  {}{external}", task.key, start_of(body))
}

fn who_wrote(question: &QuestionRow) -> String {
    match &question.last_reply {
        Some(reply) => format!("{} replied", reply.author.handle),
        None => format!("{} asks you", question.author.handle),
    }
}

fn start_of(text: &str) -> String {
    const MAX_CHARACTERS: usize = 200;

    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");

    if line.chars().count() <= MAX_CHARACTERS {
        return line;
    }

    line.chars().take(MAX_CHARACTERS - 1).chain(['…']).collect()
}

/// Names the task if the change has one, and otherwise the object.
fn change(change: &RecentChange) -> String {
    let RecentChange {
        event,
        actor_handle,
        task,
    } = change;
    let object = match task {
        Some(task) => task.key.clone(),
        None => event.subject.id.to_string(),
    };

    format!(
        "{}  {}  {}  {object}  by {actor_handle}",
        event.number,
        local_time(&event.occurred_at),
        event.event_type
    )
}
