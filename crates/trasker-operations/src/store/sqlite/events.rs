//! The SQL for a selection of events.
#![warn(clippy::wildcard_enum_match_arm)]

use rusqlite::types::Value;
use trasker_domain::{
    LaneId, ProjectId,
    access::Readable,
    events::{EventType, ObjectType},
};

use super::load::{EVENTS, json_list};
use crate::{
    events::format::{NEW_STATUS_TYPE, TASK_PROJECTS, relation},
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
    let (actor, lanes, projects) = match &group.readable {
        Readable::All => return "TRUE".to_owned(),
        Readable::BetweenTasksIn(lanes) => {
            values.push(json_list(lanes).into());

            return both_tasks_are_in_a_lane();
        }
        Readable::Tasks { lanes, projects } => return tasks(lanes, projects, values),
        Readable::Only {
            actor,
            lanes,
            projects,
        } => (actor.as_ref(), lanes, projects.as_slice()),
        Readable::WorkspaceAnd { lanes } => (None, lanes, &[][..]),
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

    if let Some(project) = current.project {
        conditions.push(format!("{project} {IN_LIST}"));
        values.push(json_list(projects).into());
    }

    format!("({})", conditions.join(" OR "))
}

/// The access to a task does not show its project. The other types of events hide
/// the project in the reply, but nothing remains of this one.
fn tasks(lanes: &[LaneId], projects: &[ProjectId], values: &mut Vec<Value>) -> String {
    let changed = EventType::TaskProjectChanged.name();
    let [old, new] = TASK_PROJECTS.map(|place| {
        values.push(json_list(projects).into());

        format!("ifnull(changes ->> '{place}', '') {IN_LIST}")
    });

    values.push(json_list(lanes).into());

    format!("((type <> '{changed}' OR {old} OR {new}) AND {LANE_OF_TASK} {IN_LIST})")
}

/// Finds the two tasks in the event, because a relation that is gone has no row.
fn both_tasks_are_in_a_lane() -> String {
    let [source, target] = [relation::SOURCE, relation::TARGET].map(relation_value);

    format!(
        "(SELECT count(*) = 2 FROM tasks
          WHERE tasks.id IN ({source}, {target}) AND tasks.lane_id {IN_LIST})"
    )
}

/// The SQL of a value of a relation in its event. The indexes of the relation
/// events have the same expression.
pub(super) fn relation_value([new, old]: [&str; 2]) -> String {
    format!("coalesce(changes ->> '{new}', changes ->> '{old}')")
}

/// Stands for the lane of an object that belongs to the workspace. `NULL` is for
/// an object that the store does not have.
const NO_LANE: &str = "workspace";

const LANE_OF_TASK: &str = "(SELECT tasks.lane_id FROM tasks WHERE tasks.id = subject_id)";

const LANE_OF_LABEL: &str =
    "(SELECT ifnull(labels.lane_id, 'workspace') FROM labels WHERE labels.id = subject_id)";

/// The SQL that finds the facts for access of the object of an event. It gives
/// the state now, because the history moves with an object.
struct CurrentFacts {
    /// The actor that the object is or belongs to.
    actor: Option<&'static str>,
    /// The lane that the object is or belongs to.
    lane: Option<&'static str>,
    /// The project that the object is or belongs to.
    project: Option<&'static str>,
}

impl CurrentFacts {
    const NONE: Self = Self {
        actor: None,
        lane: None,
        project: None,
    };

    fn of(object: ObjectType) -> Self {
        match object {
            // A relation belongs to two tasks: `both_tasks_are_in_a_lane`.
            ObjectType::Workspace | ObjectType::Relation => Self::NONE,
            ObjectType::Label => Self {
                lane: Some(LANE_OF_LABEL),
                ..Self::NONE
            },
            ObjectType::Actor => Self {
                actor: Some("subject_id"),
                ..Self::NONE
            },
            ObjectType::Token => Self {
                actor: Some("(SELECT tokens.actor_id FROM tokens WHERE tokens.id = subject_id)"),
                ..Self::NONE
            },
            ObjectType::Grant => Self {
                actor: Some("(SELECT grants.actor_id FROM grants WHERE grants.id = subject_id)"),
                lane: Some("(SELECT grants.lane_id FROM grants WHERE grants.id = subject_id)"),
                project: Some(
                    "(SELECT grants.project_id FROM grants WHERE grants.id = subject_id)",
                ),
            },
            ObjectType::Lane => Self {
                lane: Some("subject_id"),
                ..Self::NONE
            },
            ObjectType::Status => Self {
                lane: Some(
                    "(SELECT statuses.lane_id FROM statuses WHERE statuses.id = subject_id)",
                ),
                ..Self::NONE
            },
            ObjectType::Project => Self {
                project: Some("subject_id"),
                ..Self::NONE
            },
            ObjectType::Comment | ObjectType::Question => Self {
                lane: Some(
                    "(SELECT tasks.lane_id FROM comments JOIN tasks ON tasks.id = comments.task_id
                      WHERE comments.id = subject_id)",
                ),
                ..Self::NONE
            },
            ObjectType::Artifact => Self {
                lane: Some(
                    "(SELECT tasks.lane_id FROM artifacts JOIN tasks ON tasks.id = artifacts.task_id
                      WHERE artifacts.id = subject_id)",
                ),
                project: Some(
                    "(SELECT artifacts.project_id FROM artifacts WHERE artifacts.id = subject_id)",
                ),
                ..Self::NONE
            },
            ObjectType::Task => Self {
                lane: Some(LANE_OF_TASK),
                ..Self::NONE
            },
        }
    }
}
