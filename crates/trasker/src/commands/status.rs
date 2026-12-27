use clap::{Args, Subcommand, ValueEnum};
use serde::Deserialize;
use trasker_domain::Name;
use trasker_protocol::{
    ArchiveStatus, Choice, CreateStatus, Lane, ReorderStatuses, RestoreStatus, ShowLane,
    StatusOfLane, StatusType, UpdateStatus,
};
use uuid::Uuid;

use super::{call, call_with, choices, edit, exchange, key, lane};
use crate::{
    arguments::CommonArguments, error::ClientError, output::Output, selection::Selection,
    text_argument::TextArguments,
};

#[derive(Debug, Subcommand)]
pub(crate) enum StatusCommand {
    /// Stop new uses of a status. It can have no open task, and closed tasks keep
    /// it
    Archive(StatusArguments),
    /// Make a status after all others of its lane
    Create(CreateArguments),
    /// Give all statuses of a lane a new order. A type selects the first status
    /// of this type
    Reorder(ReorderArguments),
    /// Permit new uses of an archived status again
    Restore(StatusArguments),
    /// Change the name, the color or the description of a status. The type cannot
    /// change
    Update(UpdateArguments),
}

/// Selects one status. The lane of the directory has no effect.
#[derive(Debug, Args)]
pub(crate) struct StatusArguments {
    /// The name of the status, in any case, or its identifier
    status: String,

    /// The key of the lane of the status. A name needs it, and an identifier does
    /// not
    #[arg(long, value_name = "KEY")]
    lane: Option<String>,
}

#[derive(Debug, Args)]
pub(crate) struct CreateArguments {
    /// The name. No other status of the lane can have it, in any case. `-` reads
    /// standard input
    name: String,

    /// The key of the lane
    #[arg(long, value_name = "KEY")]
    lane: String,

    /// The meaning, which all rules use. It is permanent
    #[arg(long = "type", value_name = "TYPE", value_parser = choices::<StatusType>())]
    status_type: StatusType,

    /// The color for display, such as `#d73a4a`
    #[arg(long, value_name = "COLOR")]
    color: Option<String>,

    /// What the status means in this lane. `-` reads standard input
    #[arg(long, value_name = "TEXT")]
    description: Option<String>,
}

#[derive(Debug, Args)]
pub(crate) struct ReorderArguments {
    /// The key of the lane
    #[arg(long, value_name = "KEY")]
    lane: String,

    /// The next status in the new order: its name or its identifier. Repeat it
    /// for each status that is not archived. The archived ones come after them
    #[arg(long = "status", value_name = "STATUS", required = true)]
    statuses: Vec<String>,
}

#[derive(Debug, Args)]
pub(crate) struct UpdateArguments {
    #[command(flatten)]
    status: StatusArguments,

    /// The new name. `-` reads standard input
    #[arg(long)]
    name: Option<String>,

    /// The color for display, such as `#d73a4a`
    #[arg(long, value_name = "COLOR")]
    color: Option<String>,

    /// What the status means in this lane. `-` reads standard input
    #[arg(long, value_name = "TEXT")]
    description: Option<String>,

    /// Remove this value. It can repeat
    #[arg(long, value_name = "FIELD")]
    clear: Vec<ClearField>,
}

/// The values that a status does not need.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum ClearField {
    Color,
    Description,
}

pub(super) fn run(
    command: StatusCommand,
    common: &CommonArguments,
    output: Output,
) -> Result<(), ClientError> {
    match command {
        StatusCommand::Archive(arguments) => {
            let selection = Selection::find(common)?;
            let status = identifier(arguments, &selection, output)?;

            call_with(&selection, output, &ArchiveStatus { status }, full)
        }
        StatusCommand::Create(arguments) => call(common, output, &create(arguments)?, full),
        StatusCommand::Reorder(ReorderArguments { lane, statuses }) => {
            let request = ReorderStatuses {
                lane: key(&lane),
                statuses,
            };

            call(common, output, &request, lane::full)
        }
        StatusCommand::Restore(arguments) => {
            let selection = Selection::find(common)?;
            let status = identifier(arguments, &selection, output)?;

            call_with(&selection, output, &RestoreStatus { status }, full)
        }
        StatusCommand::Update(arguments) => {
            let selection = Selection::find(common)?;
            let request = update(arguments, &selection, output)?;

            call_with(&selection, output, &request, full)
        }
    }
}

fn create(arguments: CreateArguments) -> Result<CreateStatus, ClientError> {
    let CreateArguments {
        name,
        lane,
        status_type,
        color,
        description,
    } = arguments;
    let mut texts = TextArguments::default();

    Ok(CreateStatus {
        lane: key(&lane),
        name: texts.one_line(name)?,
        status_type,
        color,
        description: description.map(|text| texts.one_line(text)).transpose()?,
    })
}

fn update(
    arguments: UpdateArguments,
    selection: &Selection,
    output: Output,
) -> Result<UpdateStatus, ClientError> {
    let UpdateArguments {
        status,
        name,
        color,
        description,
        clear,
    } = arguments;
    let clears = |field| clear.contains(&field);
    let mut texts = TextArguments::default();
    let name = name.map(|text| texts.one_line(text)).transpose()?;
    let description = description.map(|text| texts.one_line(text)).transpose()?;
    let color = edit("--color", color, clears(ClearField::Color))?;
    let description = edit(
        "--description",
        description,
        clears(ClearField::Description),
    )?;

    Ok(UpdateStatus {
        status: identifier(status, selection, output)?,
        name,
        color,
        description,
    })
}

/// Finds the status. The server accepts only its identifier, because two lanes
/// can have statuses with one name.
fn identifier(
    arguments: StatusArguments,
    selection: &Selection,
    output: Output,
) -> Result<String, ClientError> {
    let StatusArguments { status, lane } = arguments;

    if Uuid::try_parse(&status).is_ok() {
        return Ok(status);
    }

    let Some(lane) = lane else {
        return Err(ClientError::Argument(
            "The name of a status needs --lane with the key of its lane. The lane of the \
             directory has no effect."
                .to_owned(),
        ));
    };
    let reply = exchange(selection, output, &ShowLane { lane: key(&lane) })?;
    let lane = Lane::deserialize(reply).map_err(|_| ClientError::ReplyNotKnown)?;
    // A text that cannot be a name belongs to no status.
    let found = Name::new(status.clone()).ok().and_then(|name| {
        lane.statuses.iter().find(|status| {
            Name::new(status.name.clone()).is_ok_and(|other| other.is_same_name(&name))
        })
    });

    found
        .map(|found| found.id.to_string())
        .ok_or(ClientError::StatusNotFound {
            name: status,
            lane: lane.key,
        })
}

fn full(reply: &StatusOfLane) -> String {
    let StatusOfLane { status, lane } = reply;
    let archived = if status.archived { "  (archived)" } else { "" };
    let mut lines = vec![format!(
        "{:<10}  {}  {}{archived}",
        lane.key,
        status.name,
        status.status_type.name()
    )];

    lines.extend(status.description.as_ref().map(|text| format!("  {text}")));
    lines.extend(
        status
            .color
            .as_ref()
            .map(|color| format!("  Color: {color}")),
    );

    lines.join("\n")
}
