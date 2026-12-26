use clap::{
    Args, Subcommand, ValueEnum,
    builder::{PossibleValuesParser, TypedValueParser},
};
use serde_json::Value;
use trasker_protocol::{
    AssignTask, Call, Choice, CreateTask, Edit, ExpectedHolder, ListTasks, Page, Priority,
    ReleaseTask, SetTaskStatus, ShowTask, StatusType, TakeTask, Task, TaskOrKey, TaskRow,
    UpdateTask,
};

use super::{PageArguments, call, call_with, exchange, list};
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
    /// Remove the assignee of a task, so that others can take it
    Release(ReleaseArguments),
    /// Move a task to a different status of its lane
    SetStatus(SetStatusArguments),
    /// Print a task with its description and its version
    Show(ShowArguments),
    /// Take a task, so that no other session can take it, and print it in full
    Take(TakeArguments),
    /// Change the title, the description, the priority or the due date of a task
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
                },
                rows,
            )
        }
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
        TaskCommand::SetStatus(arguments) => {
            let selection = Selection::find(common)?;
            let (request, read) = set_status(arguments, &selection, output)?;

            send_change(&selection, output, &request, read, changed)
        }
        TaskCommand::Show(arguments) => call(common, output, &show(&arguments), full),
        TaskCommand::Take(arguments) => {
            let selection = Selection::find(common)?;

            if selection.session.is_none() {
                output.notice(
                    "no_session",
                    "Without a session name, this hold belongs to no session, so you cannot take \
                     the task again. Give a unique name with --session or TRASKER_SESSION.",
                );
            }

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

    let mut read = ReadValues::default();
    let request = UpdateTask {
        version: expected_version(version, &task, selection, output, &mut read)?,
        task,
        title,
        description,
        priority,
        due_at,
    };

    Ok((request, read))
}

/// Joins a flag that gives a value with `--clear`, which removes it.
fn edit(flag: &str, value: Option<String>, clear: bool) -> Result<Edit<String>, ClientError> {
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
        ClientError::OutcomeUnknown { request_id, .. } => ClientError::OutcomeUnknown {
            request_id,
            read: Box::new(read),
        },
        other => other,
    })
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

/// Says how long a session holds a task. A person can thus find a worker that
/// stopped.
fn period(taken_at: &str, session: Option<&str>) -> String {
    let session = session.map_or_default(|session| format!(" in the session {session}"));

    format!("for {}{session}", length_since(taken_at))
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
