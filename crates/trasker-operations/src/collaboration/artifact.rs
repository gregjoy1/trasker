use std::collections::BTreeSet;

use serde_json::json;
use trasker_domain::{
    ArtifactId, Changed, CommentId, LaneId, Name, Timestamp, UploadId,
    access::{Guarded, Origin},
    collaboration::{
        Artifact, ArtifactContent, ArtifactFile, ArtifactParent, ArtifactUsage, FileHash, FileName,
        MediaType, NewArtifact, NewArtifactParent, ReplaceArtifactError, Uri,
    },
    work::Title,
};
use trasker_protocol::{
    self as protocol, CommentedTask, LinkedActor, LinkedProject, ObjectId, Page,
};
use uuid::Uuid;

use crate::{
    Answer, Context, OperationError, PageRequest, ProjectReference, Sender, TaskReference,
    access::{reply_origin, requested_origin},
    artifact_store::Upload,
    caller::Caller,
    fields::{ARTIFACTS, Fields, FromFields, Mistakes, Problem, UPLOAD},
    page::ListIdentity,
    reply::Reply,
    store::{ArtifactSelection, ArtifactWork, Change, Changes, ListedArtifact, Reader, StoreError},
    stored_name::StoredContent,
    work::time_text,
};

/// How a request names the object that an artifact belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "each name is the type of the object")]
pub enum ArtifactParentReference {
    Task(TaskReference),
    Comment(CommentId),
    Project(ProjectReference),
}

/// What a new artifact consists of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RequestedContent {
    /// Something in a different system.
    Link(Uri),
    /// A file that the same actor sent before.
    Upload {
        /// The identifier that the server gave to the upload.
        id: UploadId,
        /// The hash that the server gave with it.
        hash: FileHash,
        /// The name of the file.
        name: FileName,
        /// The type of the contents.
        media_type: MediaType,
    },
}

/// The checked form of [`protocol::NewArtifact`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct RequestedArtifact {
    pub title: Title,
    pub content: RequestedContent,
    pub usage: ArtifactUsage,
    pub kind: Option<Name>,
    pub origin: Option<Origin>,
}

impl RequestedArtifact {
    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let title = fields.required("title", Title::new);
        let content = requested_content(fields);
        let usage = fields.required_one_of("usage");
        let kind = fields.optional("kind", Name::new);
        let origin = fields.one_of("origin");

        Some(Self {
            title: title?,
            content: content?,
            usage: requested_usage(usage?),
            kind: kind?,
            origin: origin?.map(requested_origin),
        })
    }

    /// The artifacts that come with a new task or a new question. An upload is for
    /// one artifact, so no two of them can name the same one.
    pub(crate) fn all_of_new_object(fields: &mut Fields) -> Option<Vec<Self>> {
        let artifacts = fields.objects(ARTIFACTS, Self::from_fields)?;
        let mut uploads = BTreeSet::new();
        let repeated = artifacts
            .iter()
            .position(|artifact| match &artifact.content {
                RequestedContent::Upload { id, .. } => !uploads.insert(id.as_uuid()),
                RequestedContent::Link(_) => false,
            });

        if let Some(index) = repeated {
            fields.refuse(
                &format!("{ARTIFACTS}.{index}.{UPLOAD}"),
                Problem::new("is the upload of a different artifact. Send the file again"),
            );

            return None;
        }

        Some(artifacts)
    }
}

/// The checked form of [`protocol::AddArtifact`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct AddArtifact {
    pub parent: ArtifactParentReference,
    pub artifact: RequestedArtifact,
    pub replaces: Option<ArtifactId>,
}

impl FromFields for AddArtifact {
    type Call = protocol::AddArtifact;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let parent = requested_parent(fields);
        let artifact = RequestedArtifact::from_fields(fields);
        let replaces = fields.optional("replaces", |text| {
            Uuid::try_parse(&text)
                .map(ArtifactId::new)
                .map_err(|_| Problem::new("must be the identifier of an artifact"))
        });

        Some(Self {
            parent: parent?,
            artifact: artifact?,
            replaces: replaces?,
        })
    }
}

/// Reads the link or the file of a new artifact. The request must have exactly one.
fn requested_content(fields: &mut Fields) -> Option<RequestedContent> {
    const HASH: &str = "content_hash";
    const NAME: &str = "file_name";
    const MEDIA_TYPE: &str = "media_type";

    let uri = fields.optional("uri", Uri::new);
    let upload = fields.optional(UPLOAD, |text| {
        Uuid::try_parse(&text)
            .map(UploadId::new)
            .map_err(|_| Problem::new("must be the identifier of an upload"))
    });
    let hash = fields.optional(HASH, |text| {
        FileHash::parse(&text)
            .ok_or_else(|| Problem::new("must be the hash in the reply to the upload"))
    });
    let name = fields.optional(NAME, FileName::new);
    let media_type = fields.optional(MEDIA_TYPE, MediaType::new);
    let (uri, upload, hash, name, media_type) = (uri?, upload?, hash?, name?, media_type?);
    let values_of_file = [
        (HASH, hash.is_some()),
        (NAME, name.is_some()),
        (MEDIA_TYPE, media_type.is_some()),
    ];

    match (uri, upload, hash, name, media_type) {
        (Some(uri), None, None, None, None) => return Some(RequestedContent::Link(uri)),
        (None, Some(id), Some(hash), Some(name), Some(media_type)) => {
            return Some(RequestedContent::Upload {
                id,
                hash,
                name,
                media_type,
            });
        }
        (Some(_), Some(_), ..) => {
            fields.refuse("uri", Problem::new("cannot be together with upload"));
        }
        (None, None, ..) => {
            fields.refuse("uri", Problem::new("is missing. Give a link or an upload"));
        }
        (Some(_), None, ..) => {
            for (field, _) in values_of_file.iter().filter(|(_, is_present)| *is_present) {
                fields.refuse(field, Problem::new("cannot be together with uri"));
            }
        }
        (None, Some(_), ..) => {
            for (field, _) in values_of_file.iter().filter(|(_, is_present)| !is_present) {
                fields.refuse(field, Problem::new("is missing. An upload needs it"));
            }
        }
    }

    None
}

/// Reads the object that has the artifacts. The request must have exactly one.
fn requested_parent(fields: &mut Fields) -> Option<ArtifactParentReference> {
    let task = fields.optional("task", TaskReference::of_task);
    let comment = fields.optional("comment", |text| {
        Uuid::try_parse(&text)
            .map(CommentId::new)
            .map_err(|_| Problem::new("must be the identifier of a comment"))
    });
    let project = fields.optional("project", ProjectReference::of_project);

    let (field, problem) = match (task?, comment?, project?) {
        (Some(task), None, None) => return Some(ArtifactParentReference::Task(task)),
        (None, Some(comment), None) => return Some(ArtifactParentReference::Comment(comment)),
        (None, None, Some(project)) => return Some(ArtifactParentReference::Project(project)),
        (None, None, None) => ("task", "is missing. Give a task, a comment or a project"),
        (Some(_), Some(_), _) => ("task", "cannot be together with comment"),
        (Some(_), None, Some(_)) => ("task", "cannot be together with project"),
        (None, Some(_), Some(_)) => ("comment", "cannot be together with project"),
    };

    fields.refuse(field, Problem::new(problem));

    None
}

/// Adds a link or a file to a task, a comment or a project.
pub fn add_artifact(
    context: Context<'_>,
    sender: &Sender,
    request: AddArtifact,
) -> Answer<protocol::Artifact> {
    context.command(sender, request, |reader, caller, request| {
        let AddArtifact {
            parent,
            artifact,
            replaces,
        } = request;
        let add = |parent| {
            let older = replaces
                .map(|older| caller.readable_artifact(reader, older))
                .transpose()?;
            let older = older.as_ref().map(|older| &older.artifact);
            let (artifact, upload) = new_artifact(context, caller, parent, artifact, older)?;

            keep(context, upload)?;

            Ok::<_, OperationError>(artifact)
        };
        // The access to the parent comes first.
        let (artifact, permit) = match parent {
            ArtifactParentReference::Task(task) => {
                let (task, permit) = caller.task(reader, &task)?;

                (add(NewArtifactParent::Task(&task.task))?, permit)
            }
            ArtifactParentReference::Comment(comment) => {
                let (comment, task, permit) = caller.comment(reader, comment)?;

                (
                    add(NewArtifactParent::Comment(&comment, &task.task))?,
                    permit,
                )
            }
            ArtifactParentReference::Project(project) => {
                let (project, permit) = caller.project(reader, &project)?;

                (add(NewArtifactParent::Project(&project))?, permit)
            }
        };
        let id = artifact.object().id();
        let mut changes = permit.changes();

        changes.add(context.ids, Change::Artifact(artifact));

        Ok((changes, id))
    })
}

/// Adds the artifacts that come with a new task or a new question. An external
/// object makes them external too. Call this after all checks of the command, so
/// that a refused command uses no upload.
pub(crate) fn add_artifacts(
    context: Context<'_>,
    caller: &Caller,
    parent: NewArtifactParent<'_>,
    origin: Origin,
    artifacts: Vec<RequestedArtifact>,
    changes: &mut Changes,
) -> Result<(), OperationError> {
    let artifacts: Result<Vec<_>, _> = artifacts
        .into_iter()
        .map(|artifact| {
            let artifact = RequestedArtifact {
                origin: Some(origin.of_new_object(artifact.origin)),
                ..artifact
            };

            new_artifact(context, caller, parent, artifact, None)
        })
        .collect();
    let (artifacts, uploads): (Vec<_>, Vec<_>) = artifacts?.into_iter().unzip();

    keep(context, uploads.into_iter().flatten())?;

    for artifact in artifacts {
        changes.add(context.ids, Change::Artifact(artifact));
    }

    Ok(())
}

/// Checks a new artifact. For a file, it also gives the upload to keep.
fn new_artifact(
    context: Context<'_>,
    caller: &Caller,
    parent: NewArtifactParent<'_>,
    requested: RequestedArtifact,
    replaces: Option<&Artifact>,
) -> Result<(Changed<Artifact>, Option<Upload>), OperationError> {
    let RequestedArtifact {
        title,
        content,
        usage,
        kind,
        origin,
    } = requested;
    let (found, upload) = find_content(context, caller, content)?;
    let artifact = Artifact::add(NewArtifact {
        id: ArtifactId::new(context.ids.next()),
        parent,
        title,
        content: found,
        usage,
        kind,
        origin: caller.origin.of_new_object(origin),
        replaces,
        created_by: caller.actor(),
        created_at: caller.now,
    })
    .map_err(not_replaced)?;

    Ok((artifact, upload))
}

/// Gives the files of new artifacts their permanent place. Call this after all
/// checks, so that a refused command does not use an upload, and before the save, so
/// that an artifact always has its file.
fn keep(context: Context<'_>, uploads: impl IntoIterator<Item = Upload>) -> Result<(), StoreError> {
    uploads
        .into_iter()
        .try_for_each(|upload| context.artifacts.keep(&upload))
}

/// Gives the content of a new artifact. For a file, it also gives the upload that
/// the artifact uses.
fn find_content(
    context: Context<'_>,
    caller: &Caller,
    requested: RequestedContent,
) -> Result<(ArtifactContent, Option<Upload>), OperationError> {
    let (id, hash, name, media_type) = match requested {
        RequestedContent::Link(uri) => return Ok((ArtifactContent::Link(uri), None)),
        RequestedContent::Upload {
            id,
            hash,
            name,
            media_type,
        } => (id, hash, name, media_type),
    };
    let upload = Upload {
        id,
        owner: caller.actor(),
        hash,
    };
    let size = context
        .artifacts
        .upload_size(&upload)?
        .ok_or_else(|| OperationError::NotFound {
            object: protocol::Upload::OBJECT,
            name: id.to_string(),
        })?;
    let file = ArtifactFile {
        name,
        media_type,
        size,
        hash,
    };

    Ok((ArtifactContent::File(file), Some(upload)))
}

fn not_replaced(error: ReplaceArtifactError) -> OperationError {
    match error {
        ReplaceArtifactError::DifferentWork => {
            Mistakes::one("replaces", Problem::new(error.to_string())).into()
        }
        ReplaceArtifactError::Archived(older) => OperationError::Archived {
            object: protocol::Artifact::OBJECT,
            name: older.to_string(),
        },
    }
}

/// The checked form of [`protocol::ShowArtifact`].
#[derive(Clone, Copy, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ShowArtifact {
    pub artifact: ArtifactId,
}

impl FromFields for ShowArtifact {
    type Call = protocol::ShowArtifact;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            artifact: fields.identifier("artifact", ArtifactId::new)?,
        })
    }
}

/// Shows one artifact, also an archived one.
pub fn show_artifact(
    context: Context<'_>,
    sender: &Sender,
    request: ShowArtifact,
) -> Answer<protocol::Artifact> {
    context.query(sender, request, |reader, caller, request| {
        let (listed, _permit) = caller.artifact(reader, request.artifact)?;

        Ok(reply(&listed)?)
    })
}

/// The checked form of [`protocol::ArchiveArtifact`].
#[derive(Clone, Copy, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ArchiveArtifact {
    pub artifact: ArtifactId,
}

impl FromFields for ArchiveArtifact {
    type Call = protocol::ArchiveArtifact;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            artifact: fields.identifier("artifact", ArtifactId::new)?,
        })
    }
}

/// Hides an artifact in lists.
pub fn archive_artifact(
    context: Context<'_>,
    sender: &Sender,
    request: ArchiveArtifact,
) -> Answer<protocol::Artifact> {
    context.command(sender, request, |reader, caller, request| {
        let (listed, permit) = caller.artifact(reader, request.artifact)?;
        let mut changes = permit.changes();
        let archived = listed.artifact.archive(lane(&listed));

        changes.add(context.ids, Change::Artifact(archived));

        Ok((changes, request.artifact))
    })
}

/// The checked form of [`protocol::RestoreArtifact`].
#[derive(Clone, Copy, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct RestoreArtifact {
    pub artifact: ArtifactId,
}

impl FromFields for RestoreArtifact {
    type Call = protocol::RestoreArtifact;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            artifact: fields.identifier("artifact", ArtifactId::new)?,
        })
    }
}

/// Shows an archived artifact in lists again.
pub fn restore_artifact(
    context: Context<'_>,
    sender: &Sender,
    request: RestoreArtifact,
) -> Answer<protocol::Artifact> {
    context.command(sender, request, |reader, caller, request| {
        let (listed, permit) = caller.artifact(reader, request.artifact)?;
        let mut changes = permit.changes();
        let restored = listed.artifact.restore(lane(&listed));

        changes.add(context.ids, Change::Artifact(restored));

        Ok((changes, request.artifact))
    })
}

fn lane(listed: &ListedArtifact) -> Option<LaneId> {
    listed.scope().lane()
}

/// The checked form of [`protocol::ListArtifacts`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ListArtifacts {
    pub parent: ArtifactParentReference,
    pub archived: bool,
    pub page: PageRequest,
}

impl FromFields for ListArtifacts {
    type Call = protocol::ListArtifacts;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let parent = requested_parent(fields);
        let archived = fields.choice("archived");
        let page = PageRequest::from_fields(fields);

        Some(Self {
            parent: parent?,
            archived: archived?,
            page: page?,
        })
    }
}

/// Lists the artifacts of an object, from the oldest to the newest. The list of
/// a task also has those of its comments.
pub fn list_artifacts(
    context: Context<'_>,
    sender: &Sender,
    request: ListArtifacts,
) -> Answer<Page<protocol::Artifact>> {
    context.query(sender, request, |reader, caller, request| {
        let ListArtifacts {
            parent,
            archived,
            page,
        } = request;
        let parent = find_parent(reader, caller, &parent)?;
        let list = identity(caller, parent, archived);
        let after = page
            .after(&list)?
            .map(|(time, id)| (Timestamp::from_unix_millis(time), ArtifactId::new(id)));
        let artifacts = reader.artifacts(&ArtifactSelection {
            parent,
            with_archived: archived,
            after,
            limit: page.rows_to_load(),
        })?;
        let Page { items, next_cursor } =
            page.page(list, artifacts, |ListedArtifact { artifact, .. }| {
                (artifact.created_at().unix_millis(), artifact.id().as_uuid())
            });
        let items: Result<_, StoreError> = items.iter().map(reply).collect();

        Ok(Page {
            items: items?,
            next_cursor,
        })
    })
}

/// Finds the object that has the artifacts, for a caller that can read it.
fn find_parent(
    reader: &dyn Reader,
    caller: &Caller,
    parent: &ArtifactParentReference,
) -> Result<ArtifactParent, OperationError> {
    Ok(match parent {
        ArtifactParentReference::Task(task) => {
            let (task, _permit) = caller.task(reader, task)?;

            ArtifactParent::Task(task.task.id())
        }
        ArtifactParentReference::Comment(comment) => {
            let (comment, task, _permit) = caller.comment(reader, *comment)?;

            ArtifactParent::Comment {
                comment: comment.id(),
                task: task.task.id(),
            }
        }
        ArtifactParentReference::Project(project) => {
            let (project, _permit) = caller.project(reader, project)?;

            ArtifactParent::Project(project.id())
        }
    })
}

fn identity(caller: &Caller, parent: ArtifactParent, archived: bool) -> ListIdentity {
    let mut filters = match parent {
        ArtifactParent::Task(id) => json!({"task": id.to_string()}),
        ArtifactParent::Comment { comment, .. } => json!({"comment": comment.to_string()}),
        ArtifactParent::Project(id) => json!({"project": id.to_string()}),
    };

    if archived {
        filters["archived"] = true.into();
    }

    ListIdentity::new(caller.operation, &filters)
}

impl Reply for protocol::Artifact {
    type Id = ArtifactId;

    const OBJECT: &'static str = "artifact";

    fn read(
        reader: &dyn Reader,
        caller: &Caller,
        id: ArtifactId,
    ) -> Result<Option<Self>, StoreError> {
        reader
            .artifact(id)?
            .filter(|listed| listed.is_visible(&caller.access))
            .as_ref()
            .map(reply)
            .transpose()
    }
}

pub(super) fn reply(listed: &ListedArtifact) -> Result<protocol::Artifact, StoreError> {
    let ListedArtifact {
        artifact,
        creator,
        work,
    } = listed;
    let StoredContent {
        uri,
        file_name,
        media_type,
        size,
        content_hash,
    } = StoredContent::new(artifact.content());

    Ok(protocol::Artifact {
        id: artifact.id().as_uuid(),
        parent: reply_parent(artifact.parent().comment(), work),
        title: artifact.title().to_string(),
        uri,
        file_name,
        media_type,
        size,
        content_hash,
        usage: reply_usage(artifact.usage()),
        kind: artifact.kind().map(ToString::to_string),
        origin: reply_origin(artifact.origin()),
        replaces: artifact.replaces().map(|older| ObjectId {
            id: older.as_uuid(),
        }),
        created_by: LinkedActor {
            id: artifact.created_by().as_uuid(),
            handle: creator.to_string(),
        },
        created_at: time_text(artifact.created_at())?,
        archived: artifact.is_archived(),
    })
}

pub(crate) fn reply_parent(
    comment: Option<CommentId>,
    work: &ArtifactWork,
) -> protocol::ArtifactParent {
    match work {
        ArtifactWork::Task { id, key, lane: _ } => {
            let task = CommentedTask {
                id: id.as_uuid(),
                key: key.to_string(),
            };

            match comment {
                Some(comment) => protocol::ArtifactParent::Comment {
                    id: comment.as_uuid(),
                    task,
                },
                None => protocol::ArtifactParent::Task(task),
            }
        }
        ArtifactWork::Project { id, name } => protocol::ArtifactParent::Project(LinkedProject {
            id: id.as_uuid(),
            name: name.to_string(),
        }),
    }
}

fn reply_usage(usage: ArtifactUsage) -> protocol::ArtifactUsage {
    match usage {
        ArtifactUsage::Input => protocol::ArtifactUsage::Input,
        ArtifactUsage::Output => protocol::ArtifactUsage::Output,
    }
}

fn requested_usage(usage: protocol::ArtifactUsage) -> ArtifactUsage {
    match usage {
        protocol::ArtifactUsage::Input => ArtifactUsage::Input,
        protocol::ArtifactUsage::Output => ArtifactUsage::Output,
    }
}
