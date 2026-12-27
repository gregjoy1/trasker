use clap::Args;
use trasker_protocol::{
    AttentionReason, AttentionRow, Origin, QuestionRow, RecentChange, ShowSummary, Summary,
    SummaryPart, TaskRow,
};

use super::{call_with, task};
use crate::{
    arguments::CommonArguments,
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

    call_with(&selection, output, &ShowSummary { session }, text)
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
        part("Held tasks", held_tasks, task::row),
        part("Recent changes", recent_changes, change),
    ];

    parts.join("\n\n")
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
    };

    waiting(row, &task::row(&row.object), reason)
}

/// Shows only the start of the text, because a question can have 64 KB.
fn question(question: &QuestionRow) -> String {
    let external = if question.origin == Origin::External {
        "  (external)"
    } else {
        ""
    };

    format!(
        "{}  {}  {}{external}",
        question.id,
        question.task.key,
        start_of(&question.body)
    )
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

    match line.char_indices().nth(MAX_CHARACTERS) {
        Some((end, _)) => format!("{}...", &line[..end]),
        None => line,
    }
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
