use clap::{Args, Subcommand, ValueEnum};
use serde::Deserialize;
use trasker_protocol::{
    ArchiveLabel, CreateLabel, Label, ListLabels, Page, PageRequest, RestoreLabel, UpdateLabel,
};
use uuid::Uuid;

use super::{PageArguments, call, call_with, edit, exchange, key, keys, list};
use crate::{
    arguments::CommonArguments, error::ClientError, output::Output, selection::Selection,
    text_argument::TextArguments,
};

#[derive(Debug, Subcommand)]
pub(crate) enum LabelCommand {
    /// Stop new uses of a label. Old tasks keep it
    Archive(LabelArguments),
    /// Make a label for the workspace or for one lane
    Create(CreateArguments),
    /// List the labels that you can read, by name
    List(ListArguments),
    /// Permit new uses of an archived label again
    Restore(LabelArguments),
    /// Change the name, the color or the description of a label
    Update(UpdateArguments),
}

/// Selects one label.
#[derive(Debug, Args)]
pub(crate) struct LabelArguments {
    /// The name of the label, in any case, or its identifier
    label: String,

    /// The key of the lane that owns the label. Without it, a name means a label
    /// of the workspace
    #[arg(long, value_name = "KEY")]
    lane: Option<String>,
}

#[derive(Debug, Args)]
pub(crate) struct CreateArguments {
    /// The name. No other label for the same tasks can have it, in any case. `-`
    /// reads standard input
    name: String,

    /// The key of the lane that owns the label. Without it, the label is for the
    /// tasks of all lanes
    #[arg(long, value_name = "KEY")]
    lane: Option<String>,

    /// The color for display, such as `#d73a4a`
    #[arg(long, value_name = "COLOR")]
    color: Option<String>,

    /// What the label means. `-` reads standard input
    #[arg(long, value_name = "TEXT")]
    description: Option<String>,
}

#[derive(Debug, Args)]
pub(crate) struct ListArguments {
    /// List the labels that tasks of this lane can have, with those of the
    /// workspace. It can repeat
    #[arg(long, value_name = "KEY")]
    lane: Vec<String>,

    /// Add the archived labels
    #[arg(long)]
    archived: bool,

    #[command(flatten)]
    page: PageArguments,
}

#[derive(Debug, Args)]
pub(crate) struct UpdateArguments {
    #[command(flatten)]
    label: LabelArguments,

    /// The new name. `-` reads standard input
    #[arg(long)]
    name: Option<String>,

    /// The color for display, such as `#d73a4a`
    #[arg(long, value_name = "COLOR")]
    color: Option<String>,

    /// What the label means. `-` reads standard input
    #[arg(long, value_name = "TEXT")]
    description: Option<String>,

    /// Remove this value. It can repeat
    #[arg(long, value_name = "FIELD")]
    clear: Vec<ClearField>,
}

/// The values that a label does not need.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum ClearField {
    Color,
    Description,
}

pub(super) fn run(
    command: LabelCommand,
    common: &CommonArguments,
    output: Output,
) -> Result<(), ClientError> {
    match command {
        LabelCommand::Archive(arguments) => {
            let selection = Selection::find(common)?;
            let label = identifier(arguments, &selection, output)?;

            call_with(&selection, output, &ArchiveLabel { label }, full)
        }
        LabelCommand::Create(arguments) => call(common, output, &create(arguments)?, full),
        LabelCommand::List(arguments) => {
            let selection = Selection::find(common)?;
            let ListArguments {
                lane,
                archived,
                page,
            } = arguments;
            let lane = keys(&lane);

            list(
                &selection,
                output,
                page,
                |page| ListLabels {
                    lane: lane.clone(),
                    name: None,
                    archived,
                    page,
                },
                rows,
            )
        }
        LabelCommand::Restore(arguments) => {
            let selection = Selection::find(common)?;
            let label = identifier(arguments, &selection, output)?;

            call_with(&selection, output, &RestoreLabel { label }, full)
        }
        LabelCommand::Update(arguments) => {
            let selection = Selection::find(common)?;
            let request = update(arguments, &selection, output)?;

            call_with(&selection, output, &request, full)
        }
    }
}

fn create(arguments: CreateArguments) -> Result<CreateLabel, ClientError> {
    let CreateArguments {
        name,
        lane,
        color,
        description,
    } = arguments;
    let mut texts = TextArguments::default();

    Ok(CreateLabel {
        name: texts.one_line(name)?,
        lane: lane.map(|lane| key(&lane)),
        color,
        description: description.map(|text| texts.one_line(text)).transpose()?,
    })
}

fn update(
    arguments: UpdateArguments,
    selection: &Selection,
    output: Output,
) -> Result<UpdateLabel, ClientError> {
    let UpdateArguments {
        label,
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

    Ok(UpdateLabel {
        label: identifier(label, selection, output)?,
        name,
        color,
        description,
    })
}

/// Finds the label. The server accepts only its identifier, because two lanes
/// can have labels with one name.
fn identifier(
    arguments: LabelArguments,
    selection: &Selection,
    output: Output,
) -> Result<String, ClientError> {
    let LabelArguments { label, lane } = arguments;

    if Uuid::try_parse(&label).is_ok() {
        return Ok(label);
    }

    let lane = lane.map(|lane| key(&lane));
    let request = ListLabels {
        lane: lane.iter().cloned().collect(),
        name: Some(label.clone()),
        archived: true,
        page: PageRequest {
            limit: None,
            after: None,
        },
    };
    let reply = exchange(selection, output, &request)?;
    let found = Page::<Label>::deserialize(reply).map_err(|_| ClientError::ReplyNotKnown)?;

    // The list for a lane also has the labels of the workspace.
    found
        .items
        .into_iter()
        .find(|found| found.lane.is_some() == lane.is_some())
        .map(|found| found.id.to_string())
        .ok_or(ClientError::LabelNotFound { name: label, lane })
}

fn full(label: &Label) -> String {
    let mut lines = vec![row(label)];

    lines.extend(label.description.as_ref().map(|text| format!("  {text}")));
    lines.extend(
        label
            .color
            .as_ref()
            .map(|color| format!("  Color: {color}")),
    );

    lines.join("\n")
}

fn rows(page: &Page<Label>) -> String {
    if page.items.is_empty() {
        return "No labels.".to_owned();
    }

    page.items.iter().map(row).collect::<Vec<_>>().join("\n")
}

fn row(label: &Label) -> String {
    let scope = label
        .lane
        .as_ref()
        .map_or("workspace", |lane| lane.key.as_str());
    let archived = if label.archived { "  (archived)" } else { "" };

    format!("{scope:<10}  {}{archived}", label.name)
}
