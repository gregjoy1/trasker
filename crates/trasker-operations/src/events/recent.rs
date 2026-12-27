#![warn(clippy::wildcard_enum_match_arm)]

use trasker_domain::{
    TaskId,
    events::{Event, Subject},
    work::TaskKey,
};
use trasker_protocol::{CommentedTask, RecentChange};

use super::{list::newest_events, reply::reply};
use crate::{
    caller::Caller,
    store::{ArtifactWork, Reader, StoreError},
};

/// The newest events that the caller can read, with the names that a person needs
/// to know them.
pub(crate) fn recent_changes(
    reader: &dyn Reader,
    caller: &Caller,
    limit: u32,
) -> Result<Vec<RecentChange>, StoreError> {
    newest_events(reader, caller, limit)?
        .iter()
        .map(|event| {
            // Each caller can read the handles.
            let actor = reader.actor(event.cause.actor)?.ok_or_else(|| {
                StoreError::Damaged(format!("the event {} has no actor", event.id))
            })?;

            Ok(RecentChange {
                event: reply(event, &caller.access)?,
                actor_handle: actor.handle().to_string(),
                task: task_of(reader, event)?.map(|(id, key)| CommentedTask {
                    id: id.as_uuid(),
                    key: key.to_string(),
                }),
            })
        })
        .collect()
}

/// The task that decides who can read the event, so a reader of the event can
/// read it too.
fn task_of(reader: &dyn Reader, event: &Event) -> Result<Option<(TaskId, TaskKey)>, StoreError> {
    Ok(match event.data.subject() {
        Subject::Task(id) => reader.task(id)?.map(|saved| (id, saved.task.key().clone())),
        Subject::Comment(id) | Subject::Question(id) => reader
            .comment(id)?
            .map(|listed| (listed.comment.task(), listed.task)),
        Subject::Artifact(id) => reader.artifact(id)?.and_then(|listed| match listed.work {
            ArtifactWork::Task { id, key, .. } => Some((id, key)),
            ArtifactWork::Project { .. } => None,
        }),
        // A relation has two tasks.
        Subject::Relation(_)
        | Subject::Workspace(_)
        | Subject::Actor(_)
        | Subject::Grant(_)
        | Subject::Token(_)
        | Subject::Label(_)
        | Subject::Lane(_)
        | Subject::Status(_)
        | Subject::Project(_) => None,
    })
}
