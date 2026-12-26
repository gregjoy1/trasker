use std::collections::BTreeMap;

use clap::{
    Args, Subcommand, ValueEnum,
    builder::{PossibleValuesParser, TypedValueParser},
};
use serde_json::Value;
use trasker_protocol::{
    Choice, CreateTask, Edit, ExternalOrigin, LinkedLabel, ListTasks, Origin, Page, Priority,
    SetTaskMetadata, SetTaskStatus, ShowTask, StatusType, Task, TaskOrKey, TaskRow, UpdateTask,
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
    /// Set or remove metadata keys of a task. All changes succeed, or none do
    SetMetadata(SetMetadataArguments),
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

    /// Mark the text as external, because it came from outside, such as an email
    #[arg(long, value_name = "ORIGIN", value_parser = choices::<ExternalOrigin>())]
    origin: Option<ExternalOrigin>,

    /// The identifier in the system that the task comes from. If a task has it
    /// already, the command changes nothing and prints that task
    #[arg(long, value_name = "TEXT")]
    external_ref: Option<String>,

    /// Set a metadata key to a text. It can repeat
    #[arg(long, value_name = "KEY=TEXT", value_parser = text_entry)]
    metadata: Vec<Entry>,

    /// Set a metadata key to a number, or to true or false. It can repeat
    #[arg(long, value_name = "KEY=JSON", value_parser = json_entry)]
    metadata_json: Vec<Entry>,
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
pub(crate) struct SetMetadataArguments {
    /// The key of the task, such as `ENG-12`, or its identifier
    task: String,

    /// Set a metadata key to a text. It can repeat
    #[arg(long, value_name = "KEY=TEXT", value_parser = text_entry)]
    set: Vec<Entry>,

    /// Set a metadata key to a number, or to true or false. It can repeat
    #[arg(long, value_name = "KEY=JSON", value_parser = json_entry)]
    set_json: Vec<Entry>,

    /// Remove a metadata key. It can repeat
    #[arg(long, value_name = "KEY")]
    remove: Vec<String>,

    /// Change nothing unless this key is empty. It can repeat
    #[arg(long, value_name = "KEY")]
    if_empty: Vec<String>,

    /// Change nothing unless this key has this text. It can repeat
    #[arg(long, value_name = "KEY=TEXT", value_parser = text_entry)]
    if_value: Vec<Entry>,

    /// Change nothing unless this key has this number, or true or false. It can
    /// repeat
    #[arg(long, value_name = "KEY=JSON", value_parser = json_entry)]
    if_value_json: Vec<Entry>,

    /// The version that you read. The command is refused if the task changed
    /// after it. A metadata change does not need it
    #[arg(long, value_name = "NUMBER")]
    version: Option<i64>,
}

/// A metadata key with its value.
type Entry = (String, Value);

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
        TaskCommand::SetMetadata(arguments) => {
            call(common, output, &set_metadata(arguments)?, changed)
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
        origin,
        external_ref,
        metadata,
        metadata_json,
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
        origin,
        external_ref,
        metadata: entries([metadata, metadata_json].concat())?,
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

fn set_metadata(arguments: SetMetadataArguments) -> Result<SetTaskMetadata, ClientError> {
    let SetMetadataArguments {
        task,
        set,
        set_json,
        remove,
        if_empty,
        if_value,
        if_value_json,
        version,
    } = arguments;
    let empty =
        |keys: Vec<String>| -> Vec<_> { keys.into_iter().map(|key| (key, Value::Null)).collect() };

    Ok(SetTaskMetadata {
        task: key(&task),
        version,
        metadata: entries([set, set_json, empty(remove)].concat())?,
        expected: entries([empty(if_empty), if_value, if_value_json].concat())?,
    })
}

/// Refuses a key with two values, because the caller cannot want both.
fn entries(list: Vec<Entry>) -> Result<BTreeMap<String, Value>, ClientError> {
    let mut entries = BTreeMap::new();

    for (key, value) in list {
        if entries.contains_key(&key) {
            return Err(ClientError::Argument(format!(
                "The metadata key {key} is in the command two times. Use it only one time."
            )));
        }

        entries.insert(key, value);
    }

    Ok(entries)
}

fn text_entry(argument: &str) -> Result<Entry, &'static str> {
    let (key, text) = argument
        .split_once('=')
        .ok_or("it needs the form KEY=TEXT")?;

    Ok((key.to_owned(), text.into()))
}

fn json_entry(argument: &str) -> Result<Entry, &'static str> {
    argument
        .split_once('=')
        .and_then(|(key, json)| Some((key.to_owned(), serde_json::from_str(json).ok()?)))
        .filter(|(_, value): &Entry| value.is_number() || value.is_boolean())
        .ok_or("it needs the form KEY=JSON, with a number, true or false")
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

    if task.origin == Origin::External {
        facts.push("external".to_owned());
    }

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
    let mut lines = vec![summary(task)];

    if !task.metadata.is_empty() {
        lines.push("  Metadata:".to_owned());
    }

    // JSON shows the type of the value, and keeps a text of many lines on one.
    lines.extend(
        task.metadata
            .iter()
            .map(|(key, value)| format!("    {key}: {value}")),
    );
    lines.extend(
        task.description
            .iter()
            .map(|description| format!("\n{description}")),
    );

    lines.join("\n")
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

    lines.push(format!("  Origin: {}", task.origin.name()));

    if let Some(external_ref) = &task.external_ref {
        lines.push(format!("  External reference: {external_ref}"));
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
