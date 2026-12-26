use clap::{Args, Subcommand};
use trasker_protocol::{Event, ListEvents, Page};

use super::{PageArguments, list};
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
            // The command line accepts a key in each case, and the API only one.
            let lane: Vec<_> = lane.iter().map(|lane| lane.to_ascii_uppercase()).collect();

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
/// 64 KB.
fn row(event: &Event) -> String {
    let fields: Vec<_> = event
        .changes
        .iter()
        .filter(|(_, change)| change.old != change.new)
        // A new object has no old values, and can have a list without entries.
        .filter(|(_, change)| {
            let is_empty = change.new.as_array().is_some_and(Vec::is_empty);

            !(change.old.is_null() && is_empty)
        })
        .map(|(field, _)| field.as_str())
        .collect();
    let session = event
        .session
        .as_ref()
        .map_or_default(|session| format!(" in the session {session}"));

    format!(
        "{}  {}  {}  {}\n  By: {}{session}\n  Changed: {}",
        event.number,
        local_time(&event.occurred_at),
        event.event_type,
        event.subject.id,
        event.actor.id,
        fields.join(", ")
    )
}
