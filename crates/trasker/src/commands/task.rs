use clap::{
    Args, Subcommand, ValueEnum,
    builder::{PossibleValuesParser, TypedValueParser},
};
use trasker_protocol::{
    Choice, CreateTask, Edit, LinkedLabel, ListTasks, Page, Priority, SetTaskStatus, ShowTask,
    StatusType, Task, TaskOrKey, TaskRow, UpdateTask,
};

use super::{PageArguments, call, call_with, exchange, list};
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
    /// Move a task to a different status of its lane
    SetStatus(SetStatusArguments),
    /// Print a task with its description and its version
    Show(ShowArguments),
    /// Change the title, the description, the priority, the due date or the labels
    /// of a task
    Update(UpdateArguments),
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

    /// Give the task this label. It can repeat
    #[arg(long, value_name = "NAME")]
    label: Vec<String>,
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

#[derive(Debug, Args)]
pub(crate) struct SetStatusArguments {
    /// The key of the task, such as `ENG-12`, or its identifier
    task: String,

    /// The name of a status of the lane, in any case
    #[arg(
        required_unless_present = "status_type",
        conflicts_with = "status_type"
    )]
    status: Option<String>,

    /// Use the first status of this type
    #[arg(long = "type", value_name = "TYPE", value_parser = choices::<StatusType>())]
    status_type: Option<StatusType>,

    /// The version that you read. The command is refused if the task changed
    /// after it. An agent must always give it
    #[arg(long, value_name = "NUMBER")]
    version: Option<i64>,
}

#[derive(Debug, Args)]
pub(crate) struct UpdateArguments {
    /// The key of the task, such as `ENG-12`, or its identifier
    task: String,

    /// The version that you read. The command is refused if the task changed
    /// after it. A new title or description needs it, and an agent must always
    /// give it
    #[arg(long, value_name = "NUMBER")]
    version: Option<i64>,

    /// What the work is, in one line. `-` reads standard input
    #[arg(long, value_name = "TEXT")]
    title: Option<String>,

    /// The details, in Markdown. `-` reads standard input
    #[arg(long, value_name = "TEXT")]
    description: Option<String>,

    /// How important the task is
    #[arg(long, value_parser = choices::<Priority>())]
    priority: Option<Priority>,

    /// When the task must be complete: a date, which is the end of that day, or
    /// a time with an offset
    #[arg(long, value_name = "TIME", value_parser = time_argument)]
    due_at: Option<String>,

    /// Give the task this label. It can repeat
    #[arg(long, value_name = "NAME")]
    label: Vec<String>,

    /// Take this label from the task. It can repeat
    #[arg(long, value_name = "NAME")]
    remove_label: Vec<String>,

    /// Remove this value. It can repeat
    #[arg(long, value_name = "FIELD")]
    clear: Vec<ClearField>,
}

/// The values that a task does not need.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum ClearField {
    Description,
    DueAt,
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

            call_with(&selection, output, &request, changed)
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
        TaskCommand::SetStatus(arguments) => {
            let selection = Selection::find(common)?;
            let version = arguments.version;
            let request = set_status(arguments, &selection, output)?;

            call_with(&selection, output, &request, changed)
                .map_err(|error| name_read_version(error, version, request.version))
        }
        TaskCommand::Show(arguments) => call(common, output, &show(&arguments), full),
        TaskCommand::Update(arguments) => {
            let selection = Selection::find(common)?;
            let version = arguments.version;
            let request = update(arguments, &selection, output)?;

            call_with(&selection, output, &request, changed)
                .map_err(|error| name_read_version(error, version, request.version))
        }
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
        label,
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
        labels: label,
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

fn set_status(
    arguments: SetStatusArguments,
    selection: &Selection,
    output: Output,
) -> Result<SetTaskStatus, ClientError> {
    let SetStatusArguments {
        task,
        status,
        status_type,
        version,
    } = arguments;
    let task = key(&task);

    Ok(SetTaskStatus {
        version: expected_version(version, &task, selection, output)?,
        task,
        status,
        status_type,
    })
}

fn update(
    arguments: UpdateArguments,
    selection: &Selection,
    output: Output,
) -> Result<UpdateTask, ClientError> {
    let UpdateArguments {
        task,
        version,
        title,
        description,
        priority,
        due_at,
        label,
        remove_label,
        clear,
    } = arguments;
    let task = key(&task);
    let mut texts = TextArguments::default();
    let title = title.map(|text| texts.read(text)).transpose()?;
    let description = description.map(|text| texts.read(text)).transpose()?;
    let clears = |field| clear.contains(&field);
    let description = edit(
        "--description",
        description,
        clears(ClearField::Description),
    )?;
    let due_at = edit("--due-at", due_at, clears(ClearField::DueAt))?;

    if version.is_none() && (title.is_some() || !description.is_keep()) {
        return Err(ClientError::VersionRequired { task });
    }

    Ok(UpdateTask {
        version: expected_version(version, &task, selection, output)?,
        task,
        title,
        description,
        priority,
        due_at,
        add_labels: label,
        remove_labels: remove_label,
    })
}

/// Joins a flag that gives a value with `--clear`, which removes it.
pub(super) fn edit(
    flag: &str,
    value: Option<String>,
    clear: bool,
) -> Result<Edit<String>, ClientError> {
    match (value, clear) {
        (Some(_), true) => Err(ClientError::Argument(format!(
            "{flag} gives a value, and --clear removes it. Use only one of them."
        ))),
        (Some(value), false) => Ok(Edit::Set(value)),
        (None, true) => Ok(Edit::Clear),
        (None, false) => Ok(Edit::Keep),
    }
}

/// Gives the version that the caller read. Without one, it reads the current
/// version, which does not protect the caller from a change that it did not see.
/// A command that replaces a text must refuse before this.
fn expected_version(
    version: Option<i64>,
    task: &str,
    selection: &Selection,
    output: Output,
) -> Result<i64, ClientError> {
    if let Some(version) = version {
        return Ok(version);
    }

    if selection.request_id.is_some() {
        return Err(ClientError::RepeatNeedsVersion {
            task: task.to_owned(),
        });
    }

    let request = ShowTask {
        task: task.to_owned(),
    };
    let shown = exchange(selection, output, &request)?;

    shown["version"].as_i64().ok_or(ClientError::ReplyNotKnown)
}

/// Tells a caller that gave no version which one the lost command had.
fn name_read_version(error: ClientError, given: Option<i64>, sent: i64) -> ClientError {
    match error {
        ClientError::OutcomeUnknown { request_id, .. } => ClientError::OutcomeUnknown {
            request_id,
            read_version: given.is_none().then_some(sent),
        },
        other => other,
    }
}

/// The command line accepts a key in each case, and the API only one.
pub(super) fn key(text: &str) -> String {
    text.to_ascii_uppercase()
}

/// Permits the names of a fixed list, and shows them in the help.
fn choices<T: Choice + Send + Sync>() -> impl TypedValueParser<Value = T> {
    PossibleValuesParser::new(T::ALL.iter().map(|choice| choice.name()))
        .try_map(|name| T::from_name(&name).ok_or("it is not in the list"))
}

/// Does not repeat the description, because the caller just wrote it.
fn changed(reply: &TaskOrKey) -> String {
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

    let labels = if task.labels.is_empty() {
        String::new()
    } else {
        format!("  [{}]", label_names(&task.labels))
    };

    format!(
        "{:<10}  {:<6}  {}{labels}  ({})",
        task.key,
        task.priority.name(),
        task.title,
        facts.join(", ")
    )
}

fn label_names(labels: &[LinkedLabel]) -> String {
    let names: Vec<_> = labels.iter().map(|label| label.name.as_str()).collect();

    names.join(", ")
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

    if !task.labels.is_empty() {
        lines.push(format!("  Labels: {}", label_names(&task.labels)));
    }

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
