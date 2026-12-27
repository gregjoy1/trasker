use clap::{Args, Subcommand, ValueEnum};
use trasker_protocol::{
    ArchiveLane, CreateLane, Lane, ListLanes, Page, RestoreLane, ShowLane, Status, UpdateLane,
};

use super::{PageArguments, call, edit, key, list};
use crate::{
    arguments::CommonArguments, error::ClientError, output::Output, selection::Selection,
    text_argument::TextArguments,
};

#[derive(Debug, Subcommand)]
pub(crate) enum LaneCommand {
    /// Make a lane read-only, with its tasks and labels. It can have no open task
    Archive(LaneArguments),
    /// Make a lane with the default statuses. It needs `admin` on the workspace
    Create(CreateArguments),
    /// List the lanes that you can see, by key
    List(ListArguments),
    /// Permit changes to an archived lane again
    Restore(LaneArguments),
    /// Show a lane. With only the level `submit`, you see its name, its key and
    /// its statuses
    Show(LaneArguments),
    /// Change the name, the description or the default status of a lane. The key
    /// cannot change
    Update(UpdateArguments),
}

/// Selects one lane. The lane of the directory has no effect.
#[derive(Debug, Args)]
pub(crate) struct LaneArguments {
    /// The key of the lane, or its identifier
    lane: String,
}

#[derive(Debug, Args)]
pub(crate) struct CreateArguments {
    /// The name for display. `-` reads standard input
    name: String,

    /// The permanent key, such as `SHOP`: 2 to 10 letters and digits
    #[arg(long)]
    key: String,

    /// What the lane is for. `-` reads standard input
    #[arg(long, value_name = "TEXT")]
    description: Option<String>,
}

#[derive(Debug, Args)]
pub(crate) struct ListArguments {
    /// Add the archived lanes
    #[arg(long)]
    archived: bool,

    #[command(flatten)]
    page: PageArguments,
}

#[derive(Debug, Args)]
pub(crate) struct UpdateArguments {
    #[command(flatten)]
    lane: LaneArguments,

    /// The new name. `-` reads standard input
    #[arg(long)]
    name: Option<String>,

    /// What the lane is for. `-` reads standard input
    #[arg(long, value_name = "TEXT")]
    description: Option<String>,

    /// The name of an open status of the lane. A new task that names no status
    /// gets it
    #[arg(long, value_name = "STATUS")]
    default_status: Option<String>,

    /// Remove this value. It can repeat
    #[arg(long, value_name = "FIELD")]
    clear: Vec<ClearField>,
}

/// The values that a lane does not need.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum ClearField {
    Description,
}

pub(super) fn run(
    command: LaneCommand,
    common: &CommonArguments,
    output: Output,
) -> Result<(), ClientError> {
    match command {
        LaneCommand::Archive(LaneArguments { lane }) => {
            call(common, output, &ArchiveLane { lane: key(&lane) }, full)
        }
        LaneCommand::Create(arguments) => call(common, output, &create(arguments)?, full),
        LaneCommand::List(ListArguments { archived, page }) => {
            let selection = Selection::find(common)?;

            list(
                &selection,
                output,
                page,
                |page| ListLanes { archived, page },
                rows,
            )
        }
        LaneCommand::Restore(LaneArguments { lane }) => {
            call(common, output, &RestoreLane { lane: key(&lane) }, full)
        }
        LaneCommand::Show(LaneArguments { lane }) => {
            call(common, output, &ShowLane { lane: key(&lane) }, full)
        }
        LaneCommand::Update(arguments) => call(common, output, &update(arguments)?, full),
    }
}

fn create(arguments: CreateArguments) -> Result<CreateLane, ClientError> {
    let CreateArguments {
        name,
        key: lane_key,
        description,
    } = arguments;
    let mut texts = TextArguments::default();

    Ok(CreateLane {
        key: key(&lane_key),
        name: texts.one_line(name)?,
        description: description.map(|text| texts.one_line(text)).transpose()?,
        // Only `trasker init` connects the local agent to a lane.
        local_agent_works: false,
    })
}

fn update(arguments: UpdateArguments) -> Result<UpdateLane, ClientError> {
    let UpdateArguments {
        lane: LaneArguments { lane },
        name,
        description,
        default_status,
        clear,
    } = arguments;
    let mut texts = TextArguments::default();
    let name = name.map(|text| texts.one_line(text)).transpose()?;
    let description = description.map(|text| texts.one_line(text)).transpose()?;
    let clears_description = clear.contains(&ClearField::Description);

    Ok(UpdateLane {
        lane: key(&lane),
        name,
        description: edit("--description", description, clears_description)?,
        default_status,
    })
}

pub(super) fn full(lane: &Lane) -> String {
    let default = lane.default_status.as_ref().map(|status| status.id);
    let statuses: Vec<String> = lane
        .statuses
        .iter()
        .map(|status| {
            if status.archived {
                format!("{} (archived)", status.name)
            } else if Some(status.id) == default {
                format!("{} (default)", status.name)
            } else {
                status.name.clone()
            }
        })
        .collect();
    let mut lines = vec![row(lane)];

    lines.extend(lane.description.as_ref().map(|text| format!("  {text}")));
    lines.push(format!("  Statuses: {}", statuses.join(", ")));
    lines.extend(lane.statuses.iter().filter_map(status_details));

    lines.join("\n")
}

/// The color and the description of a status, if it has one of them.
fn status_details(status: &Status) -> Option<String> {
    let details: Vec<_> = [&status.color, &status.description]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect();

    (!details.is_empty()).then(|| format!("    {}: {}", status.name, details.join("  ")))
}

fn rows(page: &Page<Lane>) -> String {
    if page.items.is_empty() {
        return "No lanes.".to_owned();
    }

    page.items.iter().map(row).collect::<Vec<_>>().join("\n")
}

fn row(lane: &Lane) -> String {
    let archived = if lane.archived == Some(true) {
        "  (archived)"
    } else {
        ""
    };

    format!("{:<10}  {}{archived}", lane.key, lane.name)
}
