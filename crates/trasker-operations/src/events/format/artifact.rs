//! The format of the events of an artifact.

use serde::{Deserialize, Serialize};
use trasker_domain::{
    ActorId, ArtifactId, CommentId, LaneId, ProjectId, TaskId, Timestamp,
    collaboration::{Artifact, StoredArtifact, Uri},
    events::{ArtifactAdded, ArtifactArchiving, EventData},
    work::Title,
};
use uuid::Uuid;

use super::{FormatError, StoredData, Values, created_name, parse, read_name, read_optional_text};
use crate::stored_name::stored_artifact_parent;

#[derive(Debug, Serialize, Deserialize)]
struct ArtifactChanges {
    /// Also for an artifact of a comment.
    task: Values<Uuid>,
    comment: Values<Uuid>,
    project: Values<Uuid>,
    title: Values<String>,
    uri: Values<String>,
    usage: Values<String>,
    kind: Values<String>,
    origin: Values<String>,
    replaces: Values<Uuid>,
    created_by: Values<Uuid>,
    created_at: Values<i64>,
}

pub(super) fn encode_added(change: &ArtifactAdded) -> serde_json::Result<String> {
    let artifact = &change.artifact;
    let parent = artifact.parent();

    serde_json::to_string(&ArtifactChanges {
        task: Values::created_optional(parent.task().map(TaskId::as_uuid)),
        comment: Values::created_optional(parent.comment().map(CommentId::as_uuid)),
        project: Values::created_optional(parent.project().map(ProjectId::as_uuid)),
        title: Values::created(artifact.title().to_string()),
        uri: Values::created(artifact.uri().to_string()),
        usage: created_name(artifact.usage()),
        kind: Values::created_optional(artifact.kind().map(ToString::to_string)),
        origin: created_name(artifact.origin()),
        replaces: Values::created_optional(artifact.replaces().map(ArtifactId::as_uuid)),
        created_by: Values::created(artifact.created_by().as_uuid()),
        created_at: Values::created(artifact.created_at().unix_millis()),
    })
}

pub(super) fn decode_added(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: ArtifactChanges = parse(stored)?;
    let parent = stored_artifact_parent(
        changes.task.new.map(TaskId::new),
        changes.comment.new.map(CommentId::new),
        changes.project.new.map(ProjectId::new),
    );

    Ok(EventData::ArtifactAdded(ArtifactAdded {
        artifact: Artifact::from_stored(StoredArtifact {
            id: ArtifactId::new(stored.subject),
            parent: parent.ok_or(FormatError::Field("task"))?,
            title: changes
                .title
                .read("title", |title| Title::new(title).ok())?,
            uri: changes.uri.read("uri", |uri| Uri::new(uri).ok())?,
            usage: read_name(changes.usage, "usage")?,
            kind: read_optional_text(changes.kind, "kind")?,
            origin: read_name(changes.origin, "origin")?,
            replaces: changes.replaces.new.map(ArtifactId::new),
            created_by: changes
                .created_by
                .read("created_by", |id| Some(ActorId::new(id)))?,
            created_at: changes.created_at.read("created_at", |millis| {
                Some(Timestamp::from_unix_millis(millis))
            })?,
            is_archived: false,
        }),
        lane: lane(stored)?,
    }))
}

pub(super) fn decode_archiving(stored: &StoredData) -> Result<ArtifactArchiving, FormatError> {
    Ok(ArtifactArchiving {
        artifact: ArtifactId::new(stored.subject),
        lane: lane(stored)?,
    })
}

/// The event of an artifact of a project concerns no lane.
fn lane(stored: &StoredData) -> Result<Option<LaneId>, FormatError> {
    match stored.lanes[..] {
        [] => Ok(None),
        [lane] => Ok(Some(LaneId::new(lane))),
        _ => Err(FormatError::Field("lanes")),
    }
}
