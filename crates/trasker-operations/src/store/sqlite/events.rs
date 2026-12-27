//! The SQL for a selection of events.
#![warn(clippy::wildcard_enum_match_arm)]

use rusqlite::types::Value;
use trasker_domain::{
    access::Readable,
    events::{EventType, ObjectType},
};

use super::load::{EVENTS, json_list};
use crate::{
    events::format::{NEW_STATUS_TYPE, relation},
    store::{EventGroup, EventSelection},
    stored_name::StoredName,
};

/// Gives the SQL, and the values of its parameters in their order.
pub(super) fn query(selection: &EventSelection<'_>) -> (String, Vec<Value>) {
    let EventSelection {
        groups,
        lanes,
        subjects,
        after,
        before,
        newest_first,
        limit,
    } = *selection;
    let mut values = vec![Value::from(after.get())];
    let mut conditions = vec!["number > ?".to_owned()];

    if let Some(before) = before {
        conditions.push("number < ?".to_owned());
        values.push(before.get().into());
    }

    if let Some(subjects) = subjects {
        conditions.push(format!("subject_id {IN_LIST}"));
        values.push(json_list(subjects).into());
    }

    if let Some(lanes) = lanes {
        conditions.push(format!(
            "EXISTS (SELECT 1 FROM json_each(events.lanes) WHERE value {IN_LIST})"
        ));
        values.push(json_list(lanes).into());
    }

    // Without a group, nothing matches.
    let mut readable = vec!["FALSE".to_owned()];

    readable.extend(groups.iter().map(|group| {
        let types = types(group, &mut values);
        let objects = objects(group, &mut values);

        format!("({types} AND {objects})")
    }));
    conditions.push(format!("({})", readable.join(" OR ")));
    values.push(limit.into());

    let conditions = conditions.join(" AND ");
    let order = if newest_first { "DESC" } else { "ASC" };

    (
        format!(
            "{EVENTS}
             WHERE {conditions} ORDER BY number {order} LIMIT ?"
        ),
        values,
    )
}

/// The parameter is a JSON list.
const IN_LIST: &str = "IN (SELECT value FROM json_each(?))";

fn types(group: &EventGroup, values: &mut Vec<Value>) -> String {
    values.push(json_list(group.types.iter().map(|event| event.name())).into());

    if group.new_status_types.is_empty() {
        return format!("type {IN_LIST}");
    }

    let new_types = group.new_status_types.iter().map(|new| new.stored_name());

    values.push(EventType::TaskStatusChanged.name().to_owned().into());
    values.push(json_list(new_types).into());

    format!("(type {IN_LIST} OR (type = ? AND changes ->> '{NEW_STATUS_TYPE}' {IN_LIST}))")
}

/// Compares the object with the access of the caller. If the store does not
/// have the object, or does not know the fact, no one can read the event.
fn objects(group: &EventGroup, values: &mut Vec<Value>) -> String {
    let (actor, lanes) = match &group.readable {
        Readable::All => return "TRUE".to_owned(),
        Readable::BetweenTasksIn(lanes) => {
            values.push(json_list(lanes).into());

            return both_tasks_are_in_a_lane();
        }
        Readable::Only { actor, lanes } => (actor.as_ref(), lanes),
        Readable::WorkspaceAnd { lanes } => (None, lanes),
    };
    let current = CurrentFacts::of(group.object);
    let mut conditions = vec!["FALSE".to_owned()];

    if let (Some(actor), Some(owner)) = (actor, current.actor) {
        conditions.push(format!("{owner} = ?"));
        values.push(actor.to_string().into());
    }

    if let Some(lane) = current.lane {
        conditions.push(format!("{lane} {IN_LIST}"));
        values.push(json_list(lanes).into());

        if matches!(group.readable, Readable::WorkspaceAnd { .. }) {
            conditions.push(format!("{lane} = '{NO_LANE}'"));
        }
    }

    format!("({})", conditions.join(" OR "))
}

/// Finds the two tasks in the event, because a relation that is gone has no row.
fn both_tasks_are_in_a_lane() -> String {
    let [source, target] = [relation::SOURCE, relation::TARGET]
        .map(|[new, old]| format!("coalesce(changes ->> '{new}', changes ->> '{old}')"));

    format!(
        "(SELECT count(*) = 2 FROM tasks
          WHERE tasks.id IN ({source}, {target}) AND tasks.lane_id {IN_LIST})"
    )
}

/// Stands for the lane of an object that belongs to the workspace. `NULL` is for
/// an object that the store does not have.
const NO_LANE: &str = "workspace";

const LANE_OF_LABEL: &str =
    "(SELECT ifnull(labels.lane_id, 'workspace') FROM labels WHERE labels.id = subject_id)";

/// The SQL that finds the facts for access of the object of an event. It gives
/// the state now, because the history moves with an object.
struct CurrentFacts {
    /// The actor that the object is or belongs to.
    actor: Option<&'static str>,
    /// The lane that the object is or belongs to.
    lane: Option<&'static str>,
}

impl CurrentFacts {
    fn of(object: ObjectType) -> Self {
        let (actor, lane) = match object {
            // A relation belongs to two tasks: `both_tasks_are_in_a_lane`.
            ObjectType::Workspace | ObjectType::Relation => (None, None),
            ObjectType::Label => (None, Some(LANE_OF_LABEL)),
            ObjectType::Actor => (Some("subject_id"), None),
            ObjectType::Token => (
                Some("(SELECT tokens.actor_id FROM tokens WHERE tokens.id = subject_id)"),
                None,
            ),
            ObjectType::Grant => (
                Some("(SELECT grants.actor_id FROM grants WHERE grants.id = subject_id)"),
                Some("(SELECT grants.lane_id FROM grants WHERE grants.id = subject_id)"),
            ),
            ObjectType::Lane => (None, Some("subject_id")),
            ObjectType::Status => (
                None,
                Some("(SELECT statuses.lane_id FROM statuses WHERE statuses.id = subject_id)"),
            ),
            ObjectType::Comment | ObjectType::Question => (
                None,
                Some(
                    "(SELECT tasks.lane_id FROM comments JOIN tasks ON tasks.id = comments.task_id
                      WHERE comments.id = subject_id)",
                ),
            ),
            ObjectType::Task => (
                None,
                Some("(SELECT tasks.lane_id FROM tasks WHERE tasks.id = subject_id)"),
            ),
        };

        Self { actor, lane }
    }
}
