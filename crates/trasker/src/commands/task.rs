use clap::{
    Args, Subcommand,
    builder::{PossibleValuesParser, TypedValueParser},
};
use trasker_protocol::{
    Choice, CreateTask, ListTasks, Page, Priority, ShowTask, StatusType, Task, TaskOrKey, TaskRow,
};

use super::{PageArguments, call, call_with, list};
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
    /// List the open tasks that you can read, by priority and then by age
    List(ListArguments),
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
pub(crate) struct ListArguments {
    /// The key of a lane. It can repeat. Without it, the lane of the directory,
    /// or all lanes if there is none [variable: `TRASKER_LANE`]
    #[arg(long, value_name = "KEY", conflicts_with = "all_lanes")]
    lane: Vec<String>,

    /// List the tasks of all lanes, also in a directory with a lane
    #[arg(long)]
    all_lanes: bool,

    /// Add the closed tasks
    #[arg(long)]
    closed: bool,

    #[command(flatten)]
    page: PageArguments,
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
        TaskCommand::List(arguments) => {
            let selection = Selection::find(common)?;
            let ListArguments {
                lane,
                all_lanes,
                closed,
                page,
            } = arguments;
            let lane = selected_lanes(lane, all_lanes, &selection);

            list(
                &selection,
                output,
                page,
                |page| ListTasks {
                    lane: lane.clone(),
                    closed,
                    page,
                },
                rows,
            )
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

/// An empty list selects all lanes.
fn selected_lanes(named: Vec<String>, all: bool, selection: &Selection) -> Vec<String> {
    let lanes = if all || !named.is_empty() {
        named
    } else {
        selection.lane.iter().cloned().collect()
    };

    lanes.iter().map(|lane| key(lane)).collect()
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

fn rows(page: &Page<TaskRow>) -> String {
    if page.items.is_empty() {
        return "No tasks.".to_owned();
    }

    page.items.iter().map(row).collect::<Vec<_>>().join("\n")
}

fn row(task: &TaskRow) -> String {
    let mut facts = vec![task.status.name.clone()];

    facts.extend(
        task.due_at
            .as_ref()
            .map(|due_at| format!("due {}", local_time(due_at))),
    );

    if task.has_description {
        facts.push("has a description".to_owned());
    }

    format!(
        "{:<10}  {:<6}  {}  ({})",
        task.key,
        task.priority.name(),
        task.title,
        facts.join(", ")
    )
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
