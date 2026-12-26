use std::collections::BTreeMap;

use trasker_domain::{
    TaskId,
    events::EventNumber,
    work::{MetadataKey, MetadataUpdate, MetadataValue, SetMetadataError, TaskKey},
};
use trasker_protocol::{self as protocol, TaskOrKey};

use super::{task::task_reference, task_change::version_conflict};
use crate::{
    Answer, Context, Credentials, OperationError, TaskReference,
    fields::{Fields, FromFields, Problem},
    metadata::value_from_json,
    store::Change,
};

/// The checked form of [`protocol::SetTaskMetadata`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct SetTaskMetadata {
    pub task: TaskReference,
    pub version: Option<EventNumber>,
    pub update: MetadataUpdate,
}

/// Metadata keys that do not have the value that a caller expected.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "each name says which value it is")]
pub struct ChangedMetadata {
    pub task: TaskId,
    pub key: TaskKey,
    /// The caller named them, so the error can show them.
    pub metadata_keys: Vec<MetadataKey>,
}

impl FromFields for SetTaskMetadata {
    type Call = protocol::SetTaskMetadata;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let task = task_reference(fields);
        let version = fields.optional_version();
        let values = metadata_values(fields, "metadata");
        let expected = metadata_values(fields, "expected");

        if values.as_ref().is_some_and(BTreeMap::is_empty) {
            fields.refuse("metadata", Problem::new("must have one or more keys"));
        }

        Some(Self {
            task: task?,
            version: version?,
            update: MetadataUpdate {
                values: values?,
                expected: expected?,
            },
        })
    }
}

/// Reads metadata keys with their values. A key with `null` has no value.
pub(super) fn metadata_values(
    fields: &mut Fields,
    field: &str,
) -> Option<BTreeMap<MetadataKey, Option<MetadataValue>>> {
    fields.entries(field, MetadataKey::new, value_from_json)
}

/// Sets or removes metadata keys. All changes succeed, or none do.
pub fn set_task_metadata(
    context: Context<'_>,
    credentials: &Credentials,
    request: SetTaskMetadata,
) -> Answer<TaskOrKey> {
    context.command(credentials, request, |reader, caller, request| {
        let (task, permit) = caller.task(reader, &request.task)?;
        let new_state = task
            .set_metadata(request.version, request.update, caller.now)
            .map_err(|error| match error {
                SetMetadataError::VersionConflict(conflict) => {
                    version_conflict(reader, caller, &task, conflict)
                }
                SetMetadataError::MetadataChanged(changed) => {
                    OperationError::MetadataChanged(ChangedMetadata {
                        task: task.task.id(),
                        key: task.task.key().clone(),
                        metadata_keys: changed.0,
                    })
                }
                SetMetadataError::MetadataFull(full) => full.into(),
            })?;

        let mut changes = permit.changes();

        changes.add(context.ids, Change::Task(new_state));

        Ok((changes, task.task.id()))
    })
}
