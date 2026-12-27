use std::collections::BTreeMap;

use clap::{
    Args, Subcommand, ValueEnum,
    builder::{PossibleValuesParser, TypedValueParser},
};
use serde_json::Value;
use trasker_protocol::{
    AssignTask, Call, Choice, CreateTask, Edit, ExpectedHolder, ExternalOrigin, LinkedLabel,
    ListTasks, NextTask, Origin, Page, Priority, ReleaseTask, SetTaskMetadata, SetTaskStatus,
    ShowTask, StatusType, TakeTask, TakenTask, Task, TaskOrKey, TaskRow, UpdateTask,
};

use super::{
    Completion, PageArguments, call, call_with, exchange, list, relation::RelationArguments,
};
use crate::{
    arguments::CommonArguments,
    error::{ClientError, ReadValues},
    output::Output,
    selection::Selection,
    text_argument::TextArguments,
    time::{length_since, local_time, time_argument},
};

#[derive(Debug, Subcommand)]
pub(crate) enum TaskCommand {
    /// Reserve a task for one actor. Its hold starts when this actor takes it
    Assign(AssignArguments),
    /// Make a task, and print its key
    Create(CreateArguments),
    /// List the open tasks that you can read, by priority and then by age
    List(ListArguments),
    /// Take the ready task with the highest priority, and then the oldest one, and
    /// print it in full. The exit code 3 says that no task is ready
    Next(NextArguments),
    /// Remove the assignee of a task, so that others can take it
    Release(ReleaseArguments),
    /// Set or remove metadata keys of a task. All changes succeed, or none do
    SetMetadata(SetMetadataArguments),
    /// Move a task to a different status of its lane
    SetStatus(SetStatusArguments),
    /// Print a task with its description and its version
    Show(ShowArguments),
    /// Take a task, so that no other session can take it, and print it in full
    Take(TakeArguments),
    /// Change the title, the description, the priority, the due date, the parent or
    /// the labels of a task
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

    /// Make a sub-task of this task, which can be in a different lane
    #[arg(long, value_name = "TASK")]
    parent: Option<String>,

    #[command(flatten)]
    relations: RelationArguments,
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
pub(crate) struct TakeArguments {
    /// The key of the task, such as `ENG-12`, or its identifier
    task: String,
}

#[derive(Debug, Args)]
pub(crate) struct NextArguments {
    /// The key of a lane. It can repeat. Without it, the lane of the directory,
    /// or all lanes if there is none [variable: `TRASKER_LANE`]
    #[arg(long, value_name = "KEY", conflicts_with = "all_lanes")]
    lane: Vec<String>,

    /// Look in all lanes, also in a directory with a lane
    #[arg(long)]
    all_lanes: bool,
}

#[derive(Debug, Args)]
pub(crate) struct ReleaseArguments {
    /// The key of the task, such as `ENG-12`, or its identifier
    task: String,

    /// Why the work stops, in one line. `-` reads standard input
    #[arg(long, value_name = "TEXT")]
    reason: Option<String>,

    #[command(flatten)]
    expected: ExpectedArguments,
}

#[derive(Debug, Args)]
pub(crate) struct AssignArguments {
    /// The key of the task, such as `ENG-12`, or its identifier
    task: String,

    /// The handle of the new assignee, such as `greg`, or its identifier
    assignee: String,

    #[command(flatten)]
    expected: ExpectedArguments,
}

/// The holder that the caller read. Without these flags, the client reads the
/// holder itself.
#[derive(Debug, Args)]
#[command(next_help_heading = "Expected holder")]
#[expect(
    clippy::struct_field_names,
    reason = "the names of the flags come from them, and other flags have the short names"
)]
pub(crate) struct ExpectedArguments {
    /// The assignee that you read. The command is refused if the task now has a
    /// different holder. Without it, the command reads the holder itself
    #[arg(long, value_name = "ACTOR")]
    expected_assignee: Option<String>,

    /// The session that held the task
    #[arg(long, value_name = "NAME", requires = "expected_taken_at")]
    expected_session: Option<String>,

    /// The start of the hold, exactly as `task show --json` gives it
    #[arg(long, value_name = "TIME", value_parser = time_argument, requires = "expected_assignee")]
    expected_taken_at: Option<String>,

    /// The task had no assignee
    #[arg(long, conflicts_with = "expected_assignee")]
    expected_unassigned: bool,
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

    /// If the new status has the type `canceled`, cancel all open sub-tasks too,
    /// also those of sub-tasks and those in other lanes
    #[arg(long)]
    cancel_sub_tasks: bool,

    /// Release the task too
    #[arg(long)]
    release: bool,

    #[command(flatten)]
    expected: ExpectedArguments,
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

    /// The task that this one is a part of. It can be in a different lane
    #[arg(long, value_name = "TASK")]
    parent: Option<String>,

    /// Remove this value. It can repeat
    #[arg(long, value_name = "FIELD")]
    clear: Vec<ClearField>,
}

/// The values that a task does not need.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum ClearField {
    Description,
    DueAt,
    Parent,
}

pub(super) fn run(
    command: TaskCommand,
    common: &CommonArguments,
    output: Output,
) -> Result<Completion, ClientError> {
    match command {
        TaskCommand::Assign(arguments) => {
            let selection = Selection::find(common)?;
            let AssignArguments {
                task,
                assignee,
                expected,
            } = arguments;
            let task = key(&task);
            let (expected, read) = expected.holder(&task, &selection, output)?;
            let request = AssignTask {
                task,
                assignee,
                expected,
            };

            send_change(&selection, output, &request, read, changed)
        }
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
                    ..ListTasks::default()
                },
                rows,
            )
        }
        TaskCommand::Next(arguments) => return next(arguments, common, output),
        TaskCommand::Release(arguments) => {
            let selection = Selection::find(common)?;
            let ReleaseArguments {
                task,
                reason,
                expected,
            } = arguments;
            let task = key(&task);
            let mut texts = TextArguments::default();
            let reason = reason.map(|text| texts.read(text)).transpose()?;
            let (expected, read) = expected.holder(&task, &selection, output)?;
            let request = ReleaseTask {
                task,
                expected,
                reason,
            };

            send_change(&selection, output, &request, read, changed)
        }
        TaskCommand::SetMetadata(arguments) => {
            call(common, output, &set_metadata(arguments)?, changed)
        }
        TaskCommand::SetStatus(arguments) => {
            let selection = Selection::find(common)?;
            let (request, read) = set_status(arguments, &selection, output)?;

            send_change(&selection, output, &request, read, changed)
        }
        TaskCommand::Show(arguments) => call(common, output, &show(&arguments), full),
        TaskCommand::Take(arguments) => {
            let selection = Selection::find(common)?;

            warn_without_session(&selection, output);

            let request = TakeTask {
                task: key(&arguments.task),
            };

            call_with(&selection, output, &request, taken)
        }
        TaskCommand::Update(arguments) => {
            let selection = Selection::find(common)?;
            let (request, read) = update(arguments, &selection, output)?;

            send_change(&selection, output, &request, read, changed)
        }
    }
    .map(|()| Completion::Done)
}

fn next(
    arguments: NextArguments,
    common: &CommonArguments,
    output: Output,
) -> Result<Completion, ClientError> {
    let NextArguments { lane, all_lanes } = arguments;
    let selection = Selection::find(common)?;
    let request = NextTask {
        lane: selected_lanes(lane, all_lanes, &selection),
        ..NextTask::default()
    };

    warn_without_session(&selection, output);

    let reply = exchange(&selection, output, &request)?;
    let completion = match reply.get("task") {
        Some(Value::Null) => Completion::NothingYet,
        Some(_) => Completion::Done,
        None => return Err(ClientError::ReplyNotKnown),
    };

    output.reply(reply, |TakenTask { task }| {
        task.as_ref()
            .map_or_else(|| "No task is ready.".to_owned(), taken)
    })?;

    Ok(completion)
}

fn warn_without_session(selection: &Selection, output: Output) {
    if selection.session.is_none() {
        output.notice(
            "no_session",
            "Without a session name, this hold belongs to no session, so you cannot take the task \
             again. Give a unique name with --session or TRASKER_SESSION.",
        );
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
        parent,
        relations,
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
        parent: parent.map(|parent| key(&parent)),
        relations: relations.by_type(),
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
) -> Result<(SetTaskStatus, ReadValues), ClientError> {
    let SetStatusArguments {
        task,
        status,
        status_type,
        version,
        cancel_sub_tasks,
        release,
        expected,
    } = arguments;
    let task = key(&task);

    if !release && expected.is_given() {
        return Err(ClientError::Argument(
            "Only --release uses the expected holder. Add --release, or remove these flags."
                .to_owned(),
        ));
    }

    let mut read = ReadValues::default();
    let version = expected_version(version, &task, selection, output, &mut read)?;
    let expected = if release {
        let (expected, holder) = expected.holder(&task, selection, output)?;

        read.holder = holder.holder;

        Some(expected)
    } else {
        None
    };
    let request = SetTaskStatus {
        version,
        task,
        status,
        status_type,
        cancel_sub_tasks,
        release,
        expected,
    };

    Ok((request, read))
}

fn update(
    arguments: UpdateArguments,
    selection: &Selection,
    output: Output,
) -> Result<(UpdateTask, ReadValues), ClientError> {
    let UpdateArguments {
        task,
        version,
        title,
        description,
        priority,
        due_at,
        parent,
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
    let parent = parent.map(|parent| key(&parent));
    let parent = edit("--parent", parent, clears(ClearField::Parent))?;

    if version.is_none() && (title.is_some() || !description.is_keep()) {
        return Err(ClientError::VersionRequired { task });
    }

    let mut read = ReadValues::default();
    let request = UpdateTask {
        version: expected_version(version, &task, selection, output, &mut read)?,
        task,
        title,
        description,
        priority,
        due_at,
        parent,
        add_labels: label,
        remove_labels: remove_label,
    };

    Ok((request, read))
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
    read: &mut ReadValues,
) -> Result<i64, ClientError> {
    if let Some(version) = version {
        return Ok(version);
    }

    if selection.request_id.is_some() {
        return Err(ClientError::RepeatNeedsVersion {
            task: task.to_owned(),
        });
    }

    let shown = read_task(task, selection, output)?;
    let version = shown["version"]
        .as_i64()
        .ok_or(ClientError::ReplyNotKnown)?;

    read.version = Some(version);

    Ok(version)
}

impl ExpectedArguments {
    fn is_given(&self) -> bool {
        // The other two flags need this one.
        self.expected_assignee.is_some() || self.expected_unassigned
    }

    /// Gives the holder that the caller read. Without one, it reads the current
    /// holder, which does not protect a newer hold that the caller did not see.
    fn holder(
        self,
        task: &str,
        selection: &Selection,
        output: Output,
    ) -> Result<(ExpectedHolder, ReadValues), ClientError> {
        if self.is_given() {
            let given = ExpectedHolder {
                expected_assignee: self.expected_assignee,
                expected_assignee_session: self.expected_session,
                expected_taken_at: self.expected_taken_at,
            };

            return Ok((given, ReadValues::default()));
        }

        if selection.request_id.is_some() {
            return Err(ClientError::RepeatNeedsHolder {
                task: task.to_owned(),
            });
        }

        let shown = read_task(task, selection, output)?;
        let text = |value: &Value| match value {
            Value::Null => Ok(None),
            Value::String(text) => Ok(Some(text.clone())),
            _ => Err(ClientError::ReplyNotKnown),
        };
        let holder = ExpectedHolder {
            expected_assignee: text(&shown["assignee"]["id"])?,
            expected_assignee_session: text(&shown["assignee_session"])?,
            expected_taken_at: text(&shown["taken_at"])?,
        };
        let read = ReadValues {
            holder: Some(holder.clone()),
            ..ReadValues::default()
        };

        Ok((holder, read))
    }
}

fn read_task(task: &str, selection: &Selection, output: Output) -> Result<Value, ClientError> {
    let request = ShowTask {
        task: task.to_owned(),
    };

    exchange(selection, output, &request)
}

/// Sends a change to a task. If its result is not known, the error names the
/// values that the client read itself.
fn send_change<C: Call>(
    selection: &Selection,
    output: Output,
    request: &C,
    read: ReadValues,
    text: impl FnOnce(&C::Response) -> String,
) -> Result<(), ClientError> {
    call_with(selection, output, request, text).map_err(|error| match error {
        ClientError::OutcomeUnknown {
            request_id,
            repeat_error,
            ..
        } => ClientError::OutcomeUnknown {
            request_id,
            repeat_error,
            read: Box::new(read),
        },
        other => other,
    })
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

/// Prints the full task, so that an agent does not need a second command.
fn taken(reply: &TaskOrKey) -> String {
    match reply {
        TaskOrKey::Task(task) => full(task),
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

    facts.extend(task.assignee.as_ref().map(|assignee| match &task.taken_at {
        Some(taken_at) => {
            let period = period(taken_at, task.assignee_session.as_deref());

            format!("held by {} {period}", assignee.handle)
        }
        None => format!("reserved for {}", assignee.handle),
    }));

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

/// Says how long a session holds a task. A person can thus find a worker that
/// stopped.
fn period(taken_at: &str, session: Option<&str>) -> String {
    let session = session.map_or_default(|session| format!(" in the session {session}"));

    format!("for {}{session}", length_since(taken_at))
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

    if let Some(parent) = &task.parent {
        let title = parent
            .title
            .as_deref()
            .unwrap_or("a task that you cannot read");

        lines.push(format!("  Parent: {} ({title})", parent.key));
    }

    if let Some(due_at) = &task.due_at {
        lines.push(format!("  Due: {}", local_time(due_at)));
    }

    if let Some(assignee) = &task.assignee {
        let state = match &task.taken_at {
            Some(taken_at) => {
                format!(
                    "held {}",
                    period(taken_at, task.assignee_session.as_deref())
                )
            }
            None => "reserved".to_owned(),
        };

        lines.push(format!("  Assignee: {} ({state})", assignee.handle));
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
