use clap::{
    Args, Subcommand,
    builder::{PossibleValuesParser, TypedValueParser},
};
use trasker_protocol::{Choice, CreateTask, Priority, ShowTask, StatusType, Task, TaskOrKey};

use super::{call, call_with};
use crate::{
    arguments::CommonArguments,
    error::ClientError,
    output::Output,
    selection::Selection,
    text_argument::TextArguments,
    time::{local_time, time_argument},
};

#[derive(Debug, Subcommand)]
pub(crate) enum TaskCommand {
    /// Make a task, and print its key
    Create(CreateArguments),
    /// Print a task with its description and its version
    Show(ShowArguments),
}

#[derive(Debug, Args)]
pub(crate) struct CreateArguments {
    /// What the work is, in one line. `-` reads standard input
    title: String,

    /// The key of the lane. Without it, the lane of the directory [variable: `TRASKER_LANE`]
    #[arg(long, value_name = "KEY")]
    lane: Option<String>,

    /// The details, in Markdown. `-` reads standard input
    #[arg(long, value_name = "TEXT")]
    description: Option<String>,

    /// How important the task is. Without it, `medium`
    #[arg(long, value_parser = choices::<Priority>())]
    priority: Option<Priority>,

    /// When the task must be complete: a date, which is the end of that day, or
    /// a time with an offset
    #[arg(long, value_name = "TIME", value_parser = time_argument)]
    due_at: Option<String>,

    /// The name of a status of the lane. Without it, the default status
    #[arg(long, value_name = "NAME", conflicts_with = "status_type")]
    status: Option<String>,

    /// Use the first status of this type
    #[arg(long = "type", value_name = "TYPE", value_parser = choices::<StatusType>())]
    status_type: Option<StatusType>,
}

#[derive(Debug, Args)]
pub(crate) struct ShowArguments {
    /// The key of the task, such as `ENG-12`, or its identifier
    task: String,
}

pub(super) fn run(
    command: TaskCommand,
    common: &CommonArguments,
    output: Output,
) -> Result<(), ClientError> {
    match command {
        TaskCommand::Create(arguments) => {
            let selection = Selection::find(common)?;
            let request = create(arguments, &selection)?;

            call_with(&selection, output, &request, created)
        }
        TaskCommand::Show(arguments) => call(common, output, &show(&arguments), full),
    }
}

fn create(arguments: CreateArguments, selection: &Selection) -> Result<CreateTask, ClientError> {
    let CreateArguments {
        title,
        lane,
        description,
        priority,
        due_at,
        status,
        status_type,
    } = arguments;
    let lane = lane
        .or_else(|| selection.lane.clone())
        .ok_or(ClientError::LaneNotSelected)?;
    let mut texts = TextArguments::default();

    Ok(CreateTask {
        lane: key(&lane),
        title: texts.read(title)?,
        description: description.map(|text| texts.read(text)).transpose()?,
        priority,
        due_at,
        status,
        status_type,
    })
}

fn show(arguments: &ShowArguments) -> ShowTask {
    ShowTask {
        task: key(&arguments.task),
    }
}

/// The command line accepts a key in each case, and the API only one.
fn key(text: &str) -> String {
    text.to_ascii_uppercase()
}

/// Permits the names of a fixed list, and shows them in the help.
fn choices<T: Choice + Send + Sync>() -> impl TypedValueParser<Value = T> {
    PossibleValuesParser::new(T::ALL.iter().map(|choice| choice.name()))
        .try_map(|name| T::from_name(&name).ok_or("it is not in the list"))
}

/// Does not repeat the description, because the caller just wrote it.
fn created(reply: &TaskOrKey) -> String {
    match reply {
        TaskOrKey::Task(task) => summary(task),
        TaskOrKey::Key { key } => key.clone(),
    }
}

fn full(task: &Task) -> String {
    match &task.description {
        Some(description) => format!("{}\n\n{description}", summary(task)),
        None => summary(task),
    }
}

fn summary(task: &Task) -> String {
    let mut lines = vec![
        format!("{}  {}", task.key, task.title),
        format!("  Lane: {}", task.lane.key),
        format!(
            "  Status: {} ({})",
            task.status.name,
            task.status.status_type.name()
        ),
        format!("  Priority: {}", task.priority.name()),
    ];

    if let Some(due_at) = &task.due_at {
        lines.push(format!("  Due: {}", local_time(due_at)));
    }

    lines.extend([
        format!(
            "  Created: {} by {}",
            local_time(&task.created_at),
            task.created_by.handle
        ),
        format!("  Changed: {}", local_time(&task.updated_at)),
        format!("  Version: {}", task.version),
    ]);

    lines.join("\n")
}
