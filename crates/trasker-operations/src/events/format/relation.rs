//! The format of the events of a relation.

use serde::{Deserialize, Serialize};
use trasker_domain::{
    LaneId, RelationId, TaskId, Timestamp,
    events::RelationChanged,
    work::{Relation, StoredRelation},
};
use uuid::Uuid;

use super::{FormatError, StoredData, Values, parse, read_name};
use crate::stored_name::StoredName;

/// The place of one task in the changes. A relation that is gone has only old
/// values, so the check of the access reads both. It must operate also after
/// the relation is gone.
pub(crate) const SOURCE: [&str; 2] = ["$.source.new", "$.source.old"];
/// The same for the other task.
pub(crate) const TARGET: [&str; 2] = ["$.target.new", "$.target.old"];
/// The same for the type of the relation.
pub(crate) const TYPE: [&str; 2] = ["$.type.new", "$.type.old"];

#[derive(Debug, Serialize, Deserialize)]
struct RelationChanges {
    #[serde(rename = "type")]
    relation_type: Values<String>,
    source: Values<Uuid>,
    target: Values<Uuid>,
    created_at: Values<i64>,
}

pub(super) fn encode_added(change: &RelationChanged) -> serde_json::Result<String> {
    let relation = &change.relation;

    serde_json::to_string(&RelationChanges {
        relation_type: Values::created(relation.relation_type().stored_name().to_owned()),
        source: Values::created(relation.source().as_uuid()),
        target: Values::created(relation.target().as_uuid()),
        created_at: Values::created(relation.created_at().unix_millis()),
    })
}

pub(super) fn encode_removed(change: &RelationChanged) -> serde_json::Result<String> {
    let relation = &change.relation;

    serde_json::to_string(&RelationChanges {
        relation_type: Values::removed(relation.relation_type().stored_name().to_owned()),
        source: Values::removed(relation.source().as_uuid()),
        target: Values::removed(relation.target().as_uuid()),
        created_at: Values::removed(relation.created_at().unix_millis()),
    })
}

pub(super) fn decode_added(stored: &StoredData) -> Result<RelationChanged, FormatError> {
    decode(stored, parse(stored)?)
}

pub(super) fn decode_removed(stored: &StoredData) -> Result<RelationChanged, FormatError> {
    let RelationChanges {
        relation_type,
        source,
        target,
        created_at,
    } = parse(stored)?;

    decode(
        stored,
        RelationChanges {
            relation_type: relation_type.reversed(),
            source: source.reversed(),
            target: target.reversed(),
            created_at: created_at.reversed(),
        },
    )
}

/// Reads the relation from the new values.
fn decode(stored: &StoredData, changes: RelationChanges) -> Result<RelationChanged, FormatError> {
    // Two tasks of one lane concern only that lane.
    let lanes = match stored.lanes[..] {
        [lane] => [lane, lane],
        [source, target] => [source, target],
        _ => return Err(FormatError::Field("lanes")),
    };

    Ok(RelationChanged {
        relation: Relation::from_stored(StoredRelation {
            id: RelationId::new(stored.subject),
            relation_type: read_name(changes.relation_type, "type")?,
            source: changes.source.read("source", |id| Some(TaskId::new(id)))?,
            target: changes.target.read("target", |id| Some(TaskId::new(id)))?,
            created_at: changes.created_at.read("created_at", |millis| {
                Some(Timestamp::from_unix_millis(millis))
            })?,
        }),
        lanes: lanes.map(LaneId::new),
    })
}
