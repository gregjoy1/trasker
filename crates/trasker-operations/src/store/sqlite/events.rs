//! The SQL for a selection of events.
#![warn(clippy::wildcard_enum_match_arm)]

use rusqlite::types::Value;
use trasker_domain::{access::Readable, events::ObjectType};

use super::load::json_list;
use crate::store::{EventGroup, EventSelection};

/// The columns that an event needs.
pub(super) const EVENT_COLUMNS: &str = "number, format_version, id, occurred_at, actor_id, session,
        token_id, token_kind, type, subject_id, changes, caused_by, request_id";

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
            "SELECT {EVENT_COLUMNS} FROM events
             WHERE {conditions} ORDER BY number {order} LIMIT ?"
        ),
        values,
    )
}

/// The parameter is a JSON list.
const IN_LIST: &str = "IN (SELECT value FROM json_each(?))";

fn types(group: &EventGroup, values: &mut Vec<Value>) -> String {
    values.push(json_list(group.types.iter().map(|event| event.name())).into());

    format!("type {IN_LIST}")
}

/// Compares the object with the access of the caller. If the store does not
/// have the object, or does not know the fact, no one can read the event.
fn objects(group: &EventGroup, values: &mut Vec<Value>) -> String {
    let (actor, lanes) = match &group.readable {
        Readable::All => return "TRUE".to_owned(),
        Readable::Only { actor, lanes } => (actor, lanes),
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
    }

    format!("({})", conditions.join(" OR "))
}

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
            ObjectType::Workspace | ObjectType::Label => (None, None),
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
            ObjectType::Task => (
                None,
                Some("(SELECT tasks.lane_id FROM tasks WHERE tasks.id = subject_id)"),
            ),
        };

        Self { actor, lane }
    }
}
