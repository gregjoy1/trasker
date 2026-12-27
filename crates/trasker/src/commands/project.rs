use clap::{Args, Subcommand, ValueEnum};
use serde::Deserialize;
use trasker_protocol::{
    ArchiveProject, Choice, CreateProject, ListProjects, Page, PageRequest, Project, ProjectRow,
    ProjectStatus, RestoreProject, SetProjectStatus, ShowProject, UpdateProject,
};
use uuid::Uuid;

use super::{PageArguments, archived_mark, call, call_with, choices, edit, exchange, list};
use crate::{
    arguments::CommonArguments,
    error::ClientError,
    output::Output,
    selection::Selection,
    text_argument::TextArguments,
    time::{local_time, time_argument},
};

#[derive(Debug, Subcommand)]
pub(crate) enum ProjectCommand {
    /// Stop new work for a project. It keeps its name and its tasks
    Archive(ProjectArguments),
    /// Make a project for one outcome. It starts as `planned`, and it needs
    /// `work` on the workspace
    Create(CreateArguments),
    /// List the projects that you can read, by name
    List(ListArguments),
    /// Permit new work for an archived project again
    Restore(ProjectArguments),
    /// Move a project to a status. The tracker never does this itself
    SetStatus(SetStatusArguments),
    /// Print a project with its description
    Show(ProjectArguments),
    /// Change the name, the description or the target date of a project
    Update(UpdateArguments),
}

/// Selects one project.
#[derive(Debug, Args)]
pub(crate) struct ProjectArguments {
    /// The name of the project, in any case, or its identifier
    project: String,
}

#[derive(Debug, Args)]
pub(crate) struct CreateArguments {
    /// The name. No other project can have it, in any case. `-` reads standard
    /// input
    name: String,

    /// The outcome, and how to reach it, in Markdown. `-` reads standard input
    #[arg(long, value_name = "TEXT")]
    description: Option<String>,

    /// When the outcome must exist: a date, which is the end of that day, or a
    /// time with an offset
    #[arg(long, value_name = "TIME", value_parser = time_argument)]
    target_at: Option<String>,
}

#[derive(Debug, Args)]
pub(crate) struct ListArguments {
    /// Add the archived projects
    #[arg(long)]
    archived: bool,

    #[command(flatten)]
    page: PageArguments,
}

#[derive(Debug, Args)]
pub(crate) struct SetStatusArguments {
    #[command(flatten)]
    project: ProjectArguments,

    /// The new status
    #[arg(value_parser = choices::<ProjectStatus>())]
    status: ProjectStatus,
}

#[derive(Debug, Args)]
pub(crate) struct UpdateArguments {
    #[command(flatten)]
    project: ProjectArguments,

    /// The new name. `-` reads standard input
    #[arg(long)]
    name: Option<String>,

    /// The outcome, and how to reach it, in Markdown. `-` reads standard input
    #[arg(long, value_name = "TEXT")]
    description: Option<String>,

    /// When the outcome must exist: a date, which is the end of that day, or a
    /// time with an offset
    #[arg(long, value_name = "TIME", value_parser = time_argument)]
    target_at: Option<String>,

    /// Remove this value. It can repeat
    #[arg(long, value_name = "FIELD")]
    clear: Vec<ClearField>,
}

/// The values that a project does not need.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum ClearField {
    Description,
    TargetAt,
}

pub(super) fn run(
    command: ProjectCommand,
    common: &CommonArguments,
    output: Output,
) -> Result<(), ClientError> {
    match command {
        ProjectCommand::Archive(project) => {
            let selection = Selection::find(common)?;
            let project = identifier(project, &selection, output)?;

            call_with(&selection, output, &ArchiveProject { project }, short)
        }
        ProjectCommand::Create(arguments) => call(common, output, &create(arguments)?, short),
        ProjectCommand::List(ListArguments { archived, page }) => {
            let selection = Selection::find(common)?;

            list(
                &selection,
                output,
                page,
                |page| ListProjects {
                    name: None,
                    archived,
                    page,
                },
                rows,
            )
        }
        ProjectCommand::Restore(project) => {
            let selection = Selection::find(common)?;
            let project = identifier(project, &selection, output)?;

            call_with(&selection, output, &RestoreProject { project }, short)
        }
        ProjectCommand::SetStatus(SetStatusArguments { project, status }) => {
            let selection = Selection::find(common)?;
            let project = identifier(project, &selection, output)?;

            call_with(
                &selection,
                output,
                &SetProjectStatus { project, status },
                short,
            )
        }
        ProjectCommand::Show(project) => {
            let selection = Selection::find(common)?;
            let project = identifier(project, &selection, output)?;

            call_with(&selection, output, &ShowProject { project }, full)
        }
        ProjectCommand::Update(arguments) => {
            let selection = Selection::find(common)?;
            let request = update(arguments, &selection, output)?;

            call_with(&selection, output, &request, short)
        }
    }
}

fn create(arguments: CreateArguments) -> Result<CreateProject, ClientError> {
    let CreateArguments {
        name,
        description,
        target_at,
    } = arguments;
    let mut texts = TextArguments::default();

    Ok(CreateProject {
        name: texts.one_line(name)?,
        description: description.map(|text| texts.exact(text)).transpose()?,
        target_at,
    })
}

fn update(
    arguments: UpdateArguments,
    selection: &Selection,
    output: Output,
) -> Result<UpdateProject, ClientError> {
    let UpdateArguments {
        project,
        name,
        description,
        target_at,
        clear,
    } = arguments;
    let clears = |field| clear.contains(&field);
    let mut texts = TextArguments::default();
    let name = name.map(|text| texts.one_line(text)).transpose()?;
    let description = description.map(|text| texts.exact(text)).transpose()?;
    let description = edit(
        "--description",
        description,
        clears(ClearField::Description),
    )?;
    let target_at = edit("--target-at", target_at, clears(ClearField::TargetAt))?;

    Ok(UpdateProject {
        project: identifier(project, selection, output)?,
        name,
        description,
        target_at,
    })
}

/// Finds the project. The server accepts only its identifier, because a path
/// cannot contain each name.
fn identifier(
    arguments: ProjectArguments,
    selection: &Selection,
    output: Output,
) -> Result<String, ClientError> {
    let ProjectArguments { project } = arguments;

    if Uuid::try_parse(&project).is_ok() {
        return Ok(project);
    }

    let request = ListProjects {
        name: Some(project.clone()),
        archived: true,
        page: PageRequest {
            limit: None,
            after: None,
        },
    };
    let reply = exchange(selection, output, &request)?;
    let found = Page::<ProjectRow>::deserialize(reply).map_err(|_| ClientError::ReplyNotKnown)?;

    found
        .items
        .first()
        .map(|found| found.id.to_string())
        .ok_or(ClientError::ProjectNotFound { name: project })
}

fn full(project: &Project) -> String {
    let description = project
        .description
        .as_ref()
        .map(|description| format!("\n\n{description}"));

    format!("{}{}", short(project), description.unwrap_or_default())
}

/// Does not repeat the description, because the caller just wrote it.
fn short(project: &Project) -> String {
    line(
        project.status,
        &project.name,
        project.target_at.as_deref(),
        project.archived,
    )
}

fn rows(page: &Page<ProjectRow>) -> String {
    if page.items.is_empty() {
        return "No projects.".to_owned();
    }

    page.items.iter().map(row).collect::<Vec<_>>().join("\n")
}

fn row(project: &ProjectRow) -> String {
    line(
        project.status,
        &project.name,
        project.target_at.as_deref(),
        project.archived,
    )
}

fn line(status: ProjectStatus, name: &str, target_at: Option<&str>, is_archived: bool) -> String {
    let target = target_at.map_or_default(|time| format!("  (target {})", local_time(time)));
    let archived = archived_mark(is_archived);

    format!("{:<8}  {name}{target}{archived}", status.name())
}
