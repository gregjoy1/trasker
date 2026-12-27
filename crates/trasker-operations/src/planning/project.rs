use serde_json::Map;
use trasker_domain::{
    LongText, Name, ProjectId, Timestamp,
    access::{Guarded, Scope},
    planning::{NewProject, Project, ProjectStatus, ProjectUpdate},
};
use trasker_protocol::{self as protocol, Page, ProjectRow, time_from_text};
use uuid::Uuid;

use crate::{
    Answer, Context, PageRequest, Reference, Sender,
    caller::Caller,
    fields::{Fields, FromFields},
    page::ListIdentity,
    reply::Reply,
    store::{Change, Reader, StoreError},
    work::time_text,
};

/// The checked form of [`protocol::CreateProject`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct CreateProject {
    pub name: Name,
    pub description: Option<LongText>,
    pub target_at: Option<Timestamp>,
}

impl FromFields for CreateProject {
    type Call = protocol::CreateProject;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let name = fields.required("name", Name::new);
        let description = fields.optional("description", LongText::new);
        let target_at = fields.optional("target_at", |text| time_from_text(&text));

        Some(Self {
            name: name?,
            description: description?,
            target_at: target_at?,
        })
    }
}

/// Makes a project.
pub fn create_project(
    context: Context<'_>,
    sender: &Sender,
    request: CreateProject,
) -> Answer<protocol::Project> {
    context.command(sender, request, |reader, caller, request| {
        let permit = caller.check(reader, Scope::Workspace)?;
        let id = ProjectId::new(context.ids.next());
        let new = NewProject {
            id,
            name: request.name,
            description: request.description,
            target_at: request.target_at,
        };
        let project = Project::create(new, &reader.projects()?)?;

        let mut changes = permit.changes();

        changes.add(context.ids, Change::Project(project));

        Ok((changes, id))
    })
}

/// The checked form of [`protocol::ShowProject`].
#[derive(Clone, Copy, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ShowProject {
    pub project: ProjectId,
}

impl FromFields for ShowProject {
    type Call = protocol::ShowProject;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            project: project_id(fields)?,
        })
    }
}

/// Shows one project.
pub fn show_project(
    context: Context<'_>,
    sender: &Sender,
    request: ShowProject,
) -> Answer<protocol::Project> {
    context.query(sender, request, |reader, caller, request| {
        let (project, _permit) = caller.project(reader, &Reference::Id(request.project))?;

        Ok(reply(&project)?)
    })
}

/// The checked form of [`protocol::UpdateProject`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct UpdateProject {
    pub project: ProjectId,
    pub values: ProjectUpdate,
}

impl FromFields for UpdateProject {
    type Call = protocol::UpdateProject;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        fields.refuse_removal("name");

        let project = project_id(fields);
        let name = fields.optional("name", Name::new);
        let description = fields.edit("description", LongText::new);
        let target_at = fields.edit("target_at", |text| time_from_text(&text));

        Some(Self {
            project: project?,
            values: ProjectUpdate {
                name: name?,
                description: description?,
                target_at: target_at?,
            },
        })
    }
}

/// Changes the values of a project.
pub fn update_project(
    context: Context<'_>,
    sender: &Sender,
    request: UpdateProject,
) -> Answer<protocol::Project> {
    context.command(sender, request, |reader, caller, request| {
        let (project, permit) = caller.project(reader, &Reference::Id(request.project))?;
        let new_state = project.update(request.values, &reader.projects()?)?;

        let mut changes = permit.changes();

        changes.add(context.ids, Change::Project(new_state));

        Ok((changes, project.id()))
    })
}

/// The checked form of [`protocol::SetProjectStatus`].
#[derive(Clone, Copy, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct SetProjectStatus {
    pub project: ProjectId,
    pub status: ProjectStatus,
}

impl FromFields for SetProjectStatus {
    type Call = protocol::SetProjectStatus;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let project = project_id(fields);
        let status = fields.required_one_of("status");

        Some(Self {
            project: project?,
            status: requested_status(status?),
        })
    }
}

/// Moves a project to a status.
pub fn set_project_status(
    context: Context<'_>,
    sender: &Sender,
    request: SetProjectStatus,
) -> Answer<protocol::Project> {
    context.command(sender, request, |reader, caller, request| {
        let (project, permit) = caller.project(reader, &Reference::Id(request.project))?;
        let mut changes = permit.changes();

        changes.add(
            context.ids,
            Change::Project(project.set_status(request.status)),
        );

        Ok((changes, project.id()))
    })
}

/// The checked form of [`protocol::ArchiveProject`].
#[derive(Clone, Copy, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ArchiveProject {
    pub project: ProjectId,
}

impl FromFields for ArchiveProject {
    type Call = protocol::ArchiveProject;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            project: project_id(fields)?,
        })
    }
}

/// Stops new work for a project.
pub fn archive_project(
    context: Context<'_>,
    sender: &Sender,
    request: ArchiveProject,
) -> Answer<protocol::Project> {
    context.command(sender, request, |reader, caller, request| {
        let (project, permit) = caller.project(reader, &Reference::Id(request.project))?;
        let mut changes = permit.changes();

        changes.add(context.ids, Change::Project(project.archive()));

        Ok((changes, project.id()))
    })
}

/// The checked form of [`protocol::RestoreProject`].
#[derive(Clone, Copy, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct RestoreProject {
    pub project: ProjectId,
}

impl FromFields for RestoreProject {
    type Call = protocol::RestoreProject;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            project: project_id(fields)?,
        })
    }
}

/// Permits new work for an archived project again.
pub fn restore_project(
    context: Context<'_>,
    sender: &Sender,
    request: RestoreProject,
) -> Answer<protocol::Project> {
    context.command(sender, request, |reader, caller, request| {
        let (project, permit) = caller.project(reader, &Reference::Id(request.project))?;
        let mut changes = permit.changes();

        changes.add(context.ids, Change::Project(project.restore()));

        Ok((changes, project.id()))
    })
}

/// Reads the project in the path of a request. A path cannot contain each name.
fn project_id(fields: &mut Fields) -> Option<ProjectId> {
    fields.identifier("project", ProjectId::new)
}

impl Reply for protocol::Project {
    type Id = ProjectId;

    const OBJECT: &'static str = "project";

    fn read(
        reader: &dyn Reader,
        caller: &Caller,
        id: ProjectId,
    ) -> Result<Option<Self>, StoreError> {
        reader
            .project(id)?
            .filter(|project| project.is_visible(&caller.access))
            .as_ref()
            .map(reply)
            .transpose()
    }
}

/// The checked form of [`protocol::ListProjects`].
#[derive(Clone, Debug, Default)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ListProjects {
    pub name: Option<Name>,
    pub archived: bool,
    pub page: PageRequest,
}

impl FromFields for ListProjects {
    type Call = protocol::ListProjects;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let name = fields.optional("name", Name::new);
        let archived = fields.choice("archived");
        let page = PageRequest::from_fields(fields);

        Some(Self {
            name: name?,
            archived: archived?,
            page: page?,
        })
    }
}

/// Lists the projects that the caller can read, by name.
pub fn list_projects(
    context: Context<'_>,
    sender: &Sender,
    request: ListProjects,
) -> Answer<Page<ProjectRow>> {
    context.query(sender, request, |reader, caller, request| {
        let ListProjects {
            name,
            archived,
            page,
        } = request;
        let list = identity(caller, name.as_ref(), archived);
        let after: Option<(String, Uuid)> = page.after(&list)?;

        // Access needs all projects, and a workspace has few of them.
        let mut projects = reader.projects()?;

        projects.retain(|project| {
            project.is_visible(&caller.access)
                && (archived || !project.is_archived())
                && name
                    .as_ref()
                    .is_none_or(|name| project.name().is_same_name(name))
                && after.as_ref().is_none_or(|after| place(project) > *after)
        });
        projects.sort_by_cached_key(place);

        let Page { items, next_cursor } = page.page(list, projects, place);
        let items: Result<_, StoreError> = items.iter().map(row).collect();

        Ok(Page {
            items: items?,
            next_cursor,
        })
    })
}

/// The sort values of a project.
fn place(project: &Project) -> (String, Uuid) {
    (project.name().without_case(), project.id().as_uuid())
}

fn identity(caller: &Caller, name: Option<&Name>, archived: bool) -> ListIdentity {
    let mut filters = Map::new();

    if let Some(name) = name {
        filters.insert("name".to_owned(), name.without_case().into());
    }

    if archived {
        filters.insert("archived".to_owned(), true.into());
    }

    ListIdentity::new(caller.operation, &filters.into())
}

fn reply(project: &Project) -> Result<protocol::Project, StoreError> {
    Ok(protocol::Project {
        id: project.id().as_uuid(),
        name: project.name().to_string(),
        description: project.description().map(ToString::to_string),
        status: reply_status(project.status()),
        target_at: project.target_at().map(time_text).transpose()?,
        archived: project.is_archived(),
    })
}

fn row(project: &Project) -> Result<ProjectRow, StoreError> {
    Ok(ProjectRow {
        id: project.id().as_uuid(),
        name: project.name().to_string(),
        has_description: project.description().is_some(),
        status: reply_status(project.status()),
        target_at: project.target_at().map(time_text).transpose()?,
        archived: project.is_archived(),
    })
}

fn reply_status(status: ProjectStatus) -> protocol::ProjectStatus {
    match status {
        ProjectStatus::Planned => protocol::ProjectStatus::Planned,
        ProjectStatus::Active => protocol::ProjectStatus::Active,
        ProjectStatus::Done => protocol::ProjectStatus::Done,
        ProjectStatus::Canceled => protocol::ProjectStatus::Canceled,
    }
}

fn requested_status(status: protocol::ProjectStatus) -> ProjectStatus {
    match status {
        protocol::ProjectStatus::Planned => ProjectStatus::Planned,
        protocol::ProjectStatus::Active => ProjectStatus::Active,
        protocol::ProjectStatus::Done => ProjectStatus::Done,
        protocol::ProjectStatus::Canceled => ProjectStatus::Canceled,
    }
}
