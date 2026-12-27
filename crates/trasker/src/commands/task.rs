use std::collections::BTreeMap;

use clap::{Args, Subcommand, ValueEnum};
use serde_json::Value;
use trasker_protocol::{
    AssignTask, Call, Choice, CreateTask, ExpectedHolder, ExternalOrigin, LinkedLabel, ListTasks,
    MoveTaskLane, NextTask, Origin, Page, PageRequest, Priority, ReleaseTask, SetTaskMetadata,
    SetTaskStatus, ShowTask, StatusType, TakeTask, TakenTask, Task, TaskFilter, TaskOrKey, TaskRow,
    TaskSort, UpdateTask,
};

use super::{
    Completion, PageArguments,
    artifact::{AttachArguments, attach},
    call, call_with, choices, edit, exchange, indented, key, keys, list, question,
    relation::RelationArguments,
};
use crate::{
    arguments::CommonArguments,
    error::{ClientError, ReadValues},
    output::Output,
    prompt::confirm,
    selection::Selection,
    text_argument::TextArguments,
    time::{length_since, local_time, time_argument, time_before_argument},
};

#[derive(Debug, Subcommand)]
pub(crate) enum TaskCommand {
    /// Reserve a task for one actor. Its hold starts when this actor takes it
    Assign(AssignArguments),
    /// Make a task, and print its key
    Create(Box<CreateArguments>),
    /// List the open tasks that you can read, by priority and then by age. A task
    /// must match all filters
    List(Box<ListArguments>),
    /// Move a task with its full history to a different lane. It gets a new key,
    /// and the old one still finds it
    MoveLane(MoveLaneArguments),
    /// Take the ready task with the highest priority, and then the oldest one, and
    /// print it in full. The exit code 3 says that no task is ready. The task must
    /// match all filters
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
    /// Change the title, the description, the priority, the due date, the parent,
    /// the project or the labels of a task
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

    /// The name of the project, in any case, or its identifier
    #[arg(long, value_name = "NAME")]
    project: Option<String>,

    #[command(flatten)]
    relations: RelationArguments,
    /// Give the task this label. It can repeat
    #[arg(long, value_name = "NAME")]
    label: Vec<String>,

    /// Mark the text as external, because it came from outside, such as an email
    #[arg(long, value_name = "ORIGIN", value_parser = choices::<ExternalOrigin>())]
    origin: Option<ExternalOrigin>,

    /// The identifier in the system that the task comes from. If a task has it
    /// already, the command changes nothing and prints that task. `-` reads
    /// standard input
    #[arg(long, value_name = "TEXT")]
    external_ref: Option<String>,

    /// Set a metadata key to a text. It can repeat
    #[arg(long, value_name = "KEY=TEXT", value_parser = text_entry)]
    metadata: Vec<Entry>,

    /// Set a metadata key to a number, or to true or false. It can repeat
    #[arg(long, value_name = "KEY=JSON", value_parser = json_entry)]
    metadata_json: Vec<Entry>,

    #[command(flatten)]
    artifacts: AttachArguments,
}

#[derive(Debug, Args)]
#[expect(clippy::struct_excessive_bools, reason = "each one is a flag")]
pub(crate) struct ListArguments {
    /// The key of a lane. It can repeat. Without it, the lane of the directory,
    /// or all lanes if there is none [variable: `TRASKER_LANE`]
    #[arg(long, value_name = "KEY", conflicts_with = "all_lanes")]
    lane: Vec<String>,

    /// List the tasks of all lanes, also in a directory with a lane
    #[arg(long)]
    all_lanes: bool,

    /// Add the closed tasks. `--status` and `--type` do not need it
    #[arg(long)]
    closed: bool,

    #[command(flatten)]
    filter: FilterArguments,

    /// Only tasks of this project, in any case of its name. It can repeat, for one
    /// of these projects
    #[arg(long, value_name = "NAME", help_heading = FILTERS)]
    project: Vec<String>,

    /// Only tasks that this actor holds, or that are reserved for it. It can
    /// repeat, for one of these actors
    #[arg(long, value_name = "ACTOR", help_heading = FILTERS)]
    assignee: Vec<String>,

    /// Only tasks that this session holds. It can repeat, for one of these
    /// sessions
    #[arg(long, value_name = "NAME", help_heading = FILTERS)]
    assignee_session: Vec<String>,

    /// Only tasks that someone holds
    #[arg(long, help_heading = FILTERS)]
    held: bool,

    /// Only tasks that no one holds
    #[arg(long, conflicts_with = "held", help_heading = FILTERS)]
    unheld: bool,

    /// Only tasks with this priority. It can repeat, for one of these priorities
    #[arg(long, value_parser = choices::<Priority>(), help_heading = FILTERS)]
    priority: Vec<Priority>,

    /// Only tasks that were created after this day or this time
    #[arg(long, value_name = "TIME", value_parser = time_argument, help_heading = FILTERS)]
    created_after: Option<String>,

    /// Only tasks that were created before this day or this time
    #[arg(long, value_name = "TIME", value_parser = time_before_argument, help_heading = FILTERS)]
    created_before: Option<String>,

    /// Only tasks that changed last after this day or this time
    #[arg(long, value_name = "TIME", value_parser = time_argument, help_heading = FILTERS)]
    updated_after: Option<String>,

    /// Only tasks that changed last before this day or this time
    #[arg(long, value_name = "TIME", value_parser = time_before_argument, help_heading = FILTERS)]
    updated_before: Option<String>,

    /// Only tasks that are due after this day or this time
    #[arg(long, value_name = "TIME", value_parser = time_argument, help_heading = FILTERS)]
    due_after: Option<String>,

    /// Only tasks that are due before this day or this time
    #[arg(long, value_name = "TIME", value_parser = time_before_argument, help_heading = FILTERS)]
    due_before: Option<String>,

    /// Only tasks that you can take now
    #[arg(long, help_heading = FILTERS)]
    ready: bool,

    /// Only tasks that an open task blocks
    #[arg(long, help_heading = FILTERS)]
    blocked: bool,

    /// Only tasks of the type `review` that no one holds
    #[arg(long, help_heading = FILTERS)]
    waits_for_review: bool,

    /// The value that decides the order. Without it, `priority`
    #[arg(long, value_name = "VALUE", value_parser = choices::<TaskSort>())]
    sort: Option<TaskSort>,

    /// Reverse the order. Tasks without a due date are still last
    #[arg(long)]
    reverse: bool,

    #[command(flatten)]
    page: PageArguments,
}

const FILTERS: &str = "Filters";

/// The filters that `task list` and `task next` share.
#[derive(Debug, Args)]
#[command(next_help_heading = FILTERS)]
pub(crate) struct FilterArguments {
    /// Only tasks with this status, in any case of its name. It can repeat, for
    /// one of these statuses
    #[arg(long, value_name = "NAME")]
    status: Vec<String>,

    /// Only tasks whose status has this type. It can repeat, for one of these
    /// types
    #[arg(long = "type", value_name = "TYPE", value_parser = choices::<StatusType>())]
    status_type: Vec<StatusType>,

    /// Only direct sub-tasks of this task. It can repeat, for one of these
    /// parents
    #[arg(long, value_name = "TASK")]
    parent: Vec<String>,

    /// Only tasks at all levels below this task. It can repeat, for one of these
    /// tasks
    #[arg(long, value_name = "TASK")]
    below: Vec<String>,

    /// Only tasks with this label. It can repeat, for all of these labels
    #[arg(long, value_name = "NAME")]
    label: Vec<String>,

    /// Only tasks without this label. It can repeat, for none of these labels
    #[arg(long, value_name = "NAME")]
    without_label: Vec<String>,

    /// Only tasks with this text in a metadata key. It can repeat. Two values for
    /// one key mean one of these values
    #[arg(long, value_name = "KEY=TEXT")]
    metadata: Vec<String>,

    /// The same for a number, or for true or false
    #[arg(long, value_name = "KEY=JSON")]
    metadata_json: Vec<String>,
}

impl FilterArguments {
    fn filter(self) -> TaskFilter {
        let Self {
            status,
            status_type,
            parent,
            below,
            label,
            without_label,
            metadata,
            metadata_json,
        } = self;

        TaskFilter {
            status,
            status_type,
            parent: keys(&parent),
            below: keys(&below),
            label,
            without_label,
            metadata,
            metadata_json,
        }
    }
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

    /// Without `--status` and `--type`, only tasks of the type `todo`
    #[command(flatten)]
    filter: FilterArguments,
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
    /// different holder. Without it, the command reads the holder itself, and a
    /// release is refused if a different session holds the task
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
pub(crate) struct MoveLaneArguments {
    /// The key of the task, such as `ENG-12`, or its identifier
    task: String,

    /// The key of the new lane, or its identifier
    lane: String,

    /// The name of a status of the new lane. Without it, the first status with
    /// the type that the task has, or the default status of the lane. If the task
    /// is already in the lane, use `trasker task set-status`
    #[arg(long, value_name = "NAME", conflicts_with = "status_type")]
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

    /// Move the task without a question. Read first what the command warns about
    #[arg(long)]
    yes: bool,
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

    /// The project that the task is for: its name, in any case, or its identifier
    #[arg(long, value_name = "NAME")]
    project: Option<String>,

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
    Project,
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
            let request = create(*arguments, &selection, output)?;

            call_with(&selection, output, &request, changed)
        }
        TaskCommand::List(arguments) => list_tasks(*arguments, common, output),
        TaskCommand::MoveLane(arguments) => {
            let selection = Selection::find(common)?;
            let (request, read) = move_lane(arguments, &selection, output)?;

            send_change(&selection, output, &request, read, changed)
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
            let reason = reason.map(|text| texts.one_line(text)).transpose()?;
            let (expected, read) = expected.holder_to_release(&task, &selection, output)?;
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

            let request = TakeTask {
                task: key(&arguments.task),
            };
            let reply = exchange(&selection, output, &request)?;

            warn_without_session(&selection, output);
            output.reply(reply, taken)
        }
        TaskCommand::Update(arguments) => {
            let selection = Selection::find(common)?;
            let (request, read) = update(arguments, &selection, output)?;

            send_change(&selection, output, &request, read, changed)
        }
    }
    .map(|()| Completion::Done)
}

fn list_tasks(
    arguments: ListArguments,
    common: &CommonArguments,
    output: Output,
) -> Result<(), ClientError> {
    let selection = Selection::find(common)?;
    let ListArguments {
        lane,
        all_lanes,
        closed,
        filter,
        project,
        assignee,
        assignee_session,
        held,
        unheld,
        priority,
        created_after,
        created_before,
        updated_after,
        updated_before,
        due_after,
        due_before,
        ready,
        blocked,
        waits_for_review,
        sort,
        reverse,
        page,
    } = arguments;
    let request = ListTasks {
        lane: selected_lanes(lane, all_lanes, &selection),
        closed,
        filter: filter.filter(),
        project,
        assignee,
        assignee_session,
        held: (held || unheld).then_some(held),
        priority,
        created_after,
        created_before,
        updated_after,
        updated_before,
        due_after,
        due_before,
        ready: ready.then_some(true),
        blocked: blocked.then_some(true),
        waits_for_review: waits_for_review.then_some(true),
        sort,
        reverse,
        page: PageRequest {
            limit: None,
            after: None,
        },
    };

    list(
        &selection,
        output,
        page,
        |page| {
            let mut request = request.clone();

            request.page = page;
            request
        },
        rows,
    )
}

fn next(
    arguments: NextArguments,
    common: &CommonArguments,
    output: Output,
) -> Result<Completion, ClientError> {
    let NextArguments {
        lane,
        all_lanes,
        filter,
    } = arguments;
    let selection = Selection::find(common)?;
    let request = NextTask {
        lane: selected_lanes(lane, all_lanes, &selection),
        filter: filter.filter(),
    };

    let reply = exchange(&selection, output, &request)?;
    let completion = match reply.get("task") {
        Some(Value::Null) => Completion::NothingYet,
        Some(_) => {
            warn_without_session(&selection, output);

            Completion::Done
        }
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

fn create(
    arguments: CreateArguments,
    selection: &Selection,
    output: Output,
) -> Result<CreateTask, ClientError> {
    let CreateArguments {
        title,
        lane,
        description,
        priority,
        due_at,
        status,
        status_type,
        parent,
        project,
        relations,
        label,
        origin,
        external_ref,
        metadata,
        metadata_json,
        artifacts,
    } = arguments;
    let lane = lane
        .or_else(|| selection.lane.clone())
        .ok_or(ClientError::LaneNotSelected)?;
    let mut texts = TextArguments::default();

    Ok(CreateTask {
        lane: key(&lane),
        title: texts.one_line(title)?,
        description: description.map(|text| texts.exact(text)).transpose()?,
        priority,
        due_at,
        status,
        status_type,
        parent: parent.map(|parent| key(&parent)),
        project,
        relations: relations.by_type(),
        labels: label,
        origin,
        external_ref: external_ref.map(|text| texts.one_line(text)).transpose()?,
        metadata: entries([metadata, metadata_json].concat())?,
        // The last value, because a mistake in a different one must send no file.
        artifacts: attach(artifacts, selection, output)?,
    })
}

/// An empty list selects all lanes.
fn selected_lanes(named: Vec<String>, all: bool, selection: &Selection) -> Vec<String> {
    let lanes = if all || !named.is_empty() {
        named
    } else {
        selection.lane.iter().cloned().collect()
    };

    keys(&lanes)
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
        let (expected, holder) = expected.holder_to_release(&task, selection, output)?;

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

/// Reads the task before the question, so that the person decides about the task
/// as it is now. There is no question if the task is already in the lane. If it
/// moves after this read, it has a new version, and the server refuses the
/// command.
fn move_lane(
    arguments: MoveLaneArguments,
    selection: &Selection,
    output: Output,
) -> Result<(MoveTaskLane, ReadValues), ClientError> {
    let MoveLaneArguments {
        task,
        lane,
        status,
        status_type,
        version,
        cancel_sub_tasks,
        yes,
    } = arguments;
    let task = key(&task);
    let lane = key(&lane);
    let (version, read, shown) = task_to_move(version, &task, selection, output)?;

    if !shown.is_some_and(|shown| is_in_lane(&shown, &lane)) {
        output.preview(
            "move_lane",
            &format!(
                "Move {task} to the lane {lane}.\n  \
                 All readers of {lane} can then read the full history of the task, also old \
                 texts.\n  \
                 The task loses the labels of its old lane.\n  \
                 If its assignee cannot work in {lane}, the task is released.\n  \
                 For private work, make a new task in {lane}, and do not move this one."
            ),
        );
        confirm("Move the task?", yes)?;
    }

    let request = MoveTaskLane {
        task,
        version,
        lane,
        status,
        status_type,
        cancel_sub_tasks,
    };

    Ok((request, read))
}

/// Gives the expected version, and the task if the caller can read it.
fn task_to_move(
    version: Option<i64>,
    task: &str,
    selection: &Selection,
    output: Output,
) -> Result<(i64, ReadValues, Option<Value>), ClientError> {
    let Some(version) = version else {
        let (version, shown) = read_version(task, selection, output)?;
        let read = ReadValues {
            version: Some(version),
            ..ReadValues::default()
        };

        return Ok((version, read, Some(shown)));
    };

    // The command can be a repeat of a move to a lane that the caller cannot
    // read. The server then still gives the first result.
    let shown = match read_task(task, selection, output) {
        Ok(shown) => Some(shown),
        Err(ClientError::Server(body)) if body.code == "not_found" => None,
        Err(error) => return Err(error),
    };

    Ok((version, ReadValues::default(), shown))
}

/// `lane` is a key or an identifier.
fn is_in_lane(task: &Value, lane: &str) -> bool {
    ["key", "id"].iter().any(|name| {
        task["lane"][name]
            .as_str()
            .is_some_and(|value| value.eq_ignore_ascii_case(lane))
    })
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
        project,
        label,
        remove_label,
        clear,
    } = arguments;
    let task = key(&task);
    let mut texts = TextArguments::default();
    let title = title.map(|text| texts.one_line(text)).transpose()?;
    let description = description.map(|text| texts.exact(text)).transpose()?;
    let clears = |field| clear.contains(&field);
    let description = edit(
        "--description",
        description,
        clears(ClearField::Description),
    )?;
    let due_at = edit("--due-at", due_at, clears(ClearField::DueAt))?;
    let parent = parent.map(|parent| key(&parent));
    let parent = edit("--parent", parent, clears(ClearField::Parent))?;
    let project = edit("--project", project, clears(ClearField::Project))?;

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
        project,
        add_labels: label,
        remove_labels: remove_label,
    };

    Ok((request, read))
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

    let (version, _) = read_version(task, selection, output)?;

    read.version = Some(version);

    Ok(version)
}

/// Reads the task, and gives its version too.
fn read_version(
    task: &str,
    selection: &Selection,
    output: Output,
) -> Result<(i64, Value), ClientError> {
    if selection.request_id.is_some() {
        return Err(ClientError::RepeatNeedsVersion {
            task: task.to_owned(),
        });
    }

    let shown = read_task(task, selection, output)?;
    let version = shown["version"]
        .as_i64()
        .ok_or(ClientError::ReplyNotKnown)?;

    Ok((version, shown))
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

    /// The same for a release. It refuses to use the hold of a different session
    /// if the caller did not name it, because that hold can be newer than the
    /// one that the caller knows.
    fn holder_to_release(
        self,
        task: &str,
        selection: &Selection,
        output: Output,
    ) -> Result<(ExpectedHolder, ReadValues), ClientError> {
        let is_given = self.is_given();
        let (holder, read) = self.holder(task, selection, output)?;
        let is_held = holder.expected_taken_at.is_some();

        if !is_given && is_held && holder.expected_assignee_session != selection.session {
            return Err(ClientError::OtherSessionHolds {
                task: task.to_owned(),
            });
        }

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

pub(super) fn row(task: &TaskRow) -> String {
    let mut facts = vec![task.status.name.clone()];

    facts.extend(
        task.project
            .as_ref()
            .map(|project| format!("project {}", project.name)),
    );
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

    if task.calculated.is_blocked {
        facts.push("blocked".to_owned());
    }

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
    // Before the description, so that its text cannot look like a question.
    if !task.open_questions.is_empty() {
        lines.push("  Open questions:".to_owned());
    }

    lines.extend(
        task.open_questions
            .iter()
            .map(|question| indented(&indented(&question::row(question)))),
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

    if let Some(project) = &task.project {
        lines.push(format!("  Project: {}", project.name));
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

    if task.calculated.is_blocked {
        lines.push("  Blocked: yes".to_owned());
    }

    lines.push(format!("  Origin: {}", task.origin.name()));

    // The description of an external task is always external.
    if let Some(origin) = task.description_origin
        && origin != task.origin
    {
        lines.push(format!("  Description origin: {}", origin.name()));
    }

    if let Some(external_ref) = &task.external_ref {
        lines.push(format!("  External reference: {external_ref}"));
    }

    if task.comment_count > 0 {
        lines.push(format!("  Comments: {}", task.comment_count));
    }

    if task.artifact_count > 0 {
        lines.push(format!("  Artifacts: {}", task.artifact_count));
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
