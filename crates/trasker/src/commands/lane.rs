use clap::{Args, Subcommand};
use trasker_protocol::{CreateLane, Lane, ListLanes, Page};

use super::{PageArguments, call, list};
use crate::{arguments::CommonArguments, error::ClientError, output::Output, selection::Selection};

#[derive(Debug, Subcommand)]
pub(crate) enum LaneCommand {
    /// Make a lane with the default statuses. It needs `admin` on the workspace
    Create(CreateArguments),
    /// List the lanes that you can read
    List(PageArguments),
}

#[derive(Debug, Args)]
pub(crate) struct CreateArguments {
    /// The name for display
    name: String,

    /// The permanent key, such as `SHOP`: 2 to 10 letters and digits
    #[arg(long)]
    key: String,

    /// What the lane is for
    #[arg(long, value_name = "TEXT")]
    description: Option<String>,
}

pub(super) fn run(
    command: LaneCommand,
    common: &CommonArguments,
    output: Output,
) -> Result<(), ClientError> {
    match command {
        LaneCommand::Create(arguments) => call(common, output, &create(arguments), full),
        LaneCommand::List(page) => {
            let selection = Selection::find(common)?;

            list(&selection, output, page, |page| ListLanes { page }, rows)
        }
    }
}

fn create(arguments: CreateArguments) -> CreateLane {
    CreateLane {
        // The command line accepts a key in each case, and the API only one.
        key: arguments.key.to_ascii_uppercase(),
        name: arguments.name,
        description: arguments.description,
        // Only `trasker init` connects the local agent to a lane.
        local_agent_works: false,
    }
}

fn full(lane: &Lane) -> String {
    let default = lane.default_status.as_ref().map(|status| status.id);
    let statuses: Vec<String> = lane
        .statuses
        .iter()
        .map(|status| {
            if Some(status.id) == default {
                format!("{} (default)", status.name)
            } else {
                status.name.clone()
            }
        })
        .collect();
    let mut lines = vec![row(lane)];

    lines.extend(lane.description.as_ref().map(|text| format!("  {text}")));
    lines.push(format!("  Statuses: {}", statuses.join(", ")));

    lines.join("\n")
}

fn rows(page: &Page<Lane>) -> String {
    if page.items.is_empty() {
        return "No lanes.".to_owned();
    }

    page.items.iter().map(row).collect::<Vec<_>>().join("\n")
}

fn row(lane: &Lane) -> String {
    format!("{:<10}  {}", lane.key, lane.name)
}
