use clap::{Args, Subcommand};
use serde_json::json;
use trasker_protocol::{Change, Event, EventLane, HiddenValue, ListEvents, Page};

use super::{PageArguments, keys, list};
use crate::{
    arguments::CommonArguments, error::ClientError, output::Output, selection::Selection,
    time::local_time,
};

#[derive(Debug, Subcommand)]
pub(crate) enum EventCommand {
    /// List the events that you can read, from the oldest to the newest
    List(ListArguments),
}

#[derive(Debug, Args)]
pub(crate) struct ListArguments {
    /// The key of a lane that the events concern. It can repeat. Without it, all
    /// lanes, also in a directory with a lane
    #[arg(long, value_name = "KEY")]
    lane: Vec<String>,

    /// A type of event, such as `task.created`, or a group of types, such as
    /// `task`. It can repeat
    #[arg(long = "type", value_name = "TYPE")]
    event_type: Vec<String>,

    /// The object that changed: the key of a task or a lane in uppercase, the
    /// handle of an actor, or an identifier. It can repeat
    #[arg(long, value_name = "OBJECT")]
    subject: Vec<String>,

    /// Show the newest events first
    #[arg(long)]
    newest_first: bool,

    #[command(flatten)]
    page: PageArguments,
}

pub(super) fn run(
    command: EventCommand,
    common: &CommonArguments,
    output: Output,
) -> Result<(), ClientError> {
    match command {
        EventCommand::List(arguments) => {
            let selection = Selection::find(common)?;
            let ListArguments {
                lane,
                event_type,
                subject,
                newest_first,
                page,
            } = arguments;
            let lane = keys(&lane);

            list(
                &selection,
                output,
                page,
                |page| ListEvents {
                    lane: lane.clone(),
                    event_type: event_type.clone(),
                    subject: subject.clone(),
                    // Only for programs that use the API.
                    position: None,
                    newest_first,
                    page,
                },
                rows,
            )
        }
    }
}

fn rows(page: &Page<Event>) -> String {
    if page.items.is_empty() {
        return "No events.".to_owned();
    }

    page.items.iter().map(row).collect::<Vec<_>>().join("\n")
}

/// Shows the names of the fields and not their values, because a text can have
/// 64 KB. Only the reason of a release has a line, because it is short and
/// nothing else shows it.
fn row(event: &Event) -> String {
    let fields: Vec<_> = event
        .changes
        .iter()
        .filter(|(_, change)| is_changed(change))
        .map(|(field, _)| field.as_str())
        .collect();
    let session = event
        .session
        .as_ref()
        .map_or_default(|session| format!(" in the session {session}"));

    format!(
        "{}  {}  {}  {}\n  By: {}{session}\n  Changed: {}{}{}",
        event.number,
        local_time(&event.occurred_at),
        event.event_type,
        event.subject.id,
        event.actor.id,
        fields.join(", "),
        reason(event),
        hidden_lanes(event)
    )
}

/// A line for the reason of a release, or nothing.
fn reason(event: &Event) -> String {
    event
        .changes
        .get("reason")
        .and_then(|change| change.new.as_str())
        .map_or_default(|reason| format!("\n  Reason: {reason}"))
}

/// Two hidden values look equal. But an event has only one for each side of a
/// change, so the field changed.
fn is_changed(change: &Change) -> bool {
    change.old != change.new || change.old == json!(HiddenValue::HIDDEN)
}

/// A line for the lanes that the reply hides, or nothing.
fn hidden_lanes(event: &Event) -> String {
    let count = event
        .lanes
        .iter()
        .filter(|lane| matches!(lane, EventLane::Hidden(_)))
        .count();

    match count {
        0 => String::new(),
        1 => "\n  Hidden: 1 lane that you cannot read".to_owned(),
        _ => format!("\n  Hidden: {count} lanes that you cannot read"),
    }
}
