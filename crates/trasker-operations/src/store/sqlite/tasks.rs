//! The SQL for a selection of tasks. A test with random workspaces compares it
//! with the rules of the domain.

use rusqlite::types::Value;
use trasker_domain::{
    ActorId, LaneId, TaskId,
    events::EventType,
    flow::StatusType,
    work::{RelationType, TaskFilter, TaskOrder, TaskPlace, TaskSort, TaskWait, TimeRange},
};

use super::load::json_list;
use crate::{
    events::format::{NEW_STATUS_TYPE, OLD_STATUS_TYPE},
    metadata::value_to_json,
    store::{TaskSelection, WaitSelection},
    stored_name::StoredName,
};

/// Gives the SQL, and the values of its parameters in their order.
///
/// It finds the page first, and then loads the other values only for the rows of
/// the page. In the usual order, the index `tasks_by_status` alone gives the
/// page. For one task, `SQLite` then reads each status only until it finds the
/// first one.
pub(super) fn query(selection: &TaskSelection<'_>) -> (String, Vec<Value>) {
    let TaskSelection {
        lanes,
        filter,
        readable_lanes,
        free_for,
        order,
        after,
        limit,
    } = *selection;
    let mut parameters = Parameters::default();
    let statuses = statuses(&mut parameters, lanes, filter, free_for);
    let rank = rank(order);
    let mut conditions = vec![format!("status_id IN {statuses}")];

    conditions.extend(after.map(|after| after_place(&mut parameters, &rank, after)));
    conditions.extend(free_for.map(|actor| is_free(&mut parameters, actor)));
    add_filter(&mut conditions, &mut parameters, filter, readable_lanes);

    page(parameters, &rank, &conditions, limit)
}

/// The same for the longest waits, which are first. The column `rank` gives the
/// start of each wait.
pub(super) fn waiting_query(selection: &WaitSelection<'_>) -> (String, Vec<Value>) {
    let WaitSelection {
        wait,
        lanes,
        filter,
        limit,
    } = *selection;
    let mut parameters = Parameters::default();
    let statuses = statuses(&mut parameters, lanes, filter, None);
    let mut conditions = vec![format!("status_id IN {statuses}")];

    add_filter(&mut conditions, &mut parameters, filter, lanes);

    page(parameters, &wait_start(wait), &conditions, limit)
}

/// The rule of `TaskWait`.
fn wait_start(wait: TaskWait) -> String {
    if wait == TaskWait::Held {
        return "taken_at".to_owned();
    }

    let changed = EventType::TaskStatusChanged.name();
    let events: Vec<_> = wait
        .starts_with()
        .iter()
        .map(|event| format!("'{}'", event.name()))
        .collect();
    let events = events.join(", ");

    format!(
        "ifnull(
            (SELECT occurred_at FROM events
             WHERE subject_id = tasks.id AND type IN ({events})
                AND (type <> '{changed}'
                    OR changes ->> '{OLD_STATUS_TYPE}' <> changes ->> '{NEW_STATUS_TYPE}')
             ORDER BY number DESC LIMIT 1),
            created_at)"
    )
}

/// The first tasks with these conditions. The lowest rank is first.
fn page(
    mut parameters: Parameters,
    rank: &str,
    conditions: &[String],
    limit: u32,
) -> (String, Vec<Value>) {
    let conditions = conditions.join(" AND ");
    let limit = parameters.add(limit);
    let is_blocked = is_blocked();
    let has_open_sub_tasks = has_open_sub_tasks();
    let sql = format!(
        "WITH page AS MATERIALIZED (
            SELECT id, {rank} AS rank FROM tasks
            WHERE {conditions}
            ORDER BY {rank}, created_at, id LIMIT {limit}
         )
         SELECT page.rank, tasks.id, lanes.key AS lane_key, tasks.number, title,
            tasks.description IS NOT NULL AS has_description, tasks.lane_id, status_id,
            statuses.name AS status_name, statuses.type AS status_type, project_id,
            projects.name AS project_name, priority, due_at, assignee_id, assignees.handle AS assignee, assignee_session, taken_at,
            tasks.origin, external_ref, created_by, actors.handle AS creator, created_at,
            updated_at, version,
            {is_blocked} AS is_blocked, {has_open_sub_tasks} AS has_open_sub_tasks,
            (SELECT json_group_array(json_array(labels.id, labels.name))
             FROM task_labels JOIN labels ON labels.id = label_id
             WHERE task_id = tasks.id) AS labels
         FROM page
         JOIN tasks ON tasks.id = page.id
         JOIN lanes ON lanes.id = tasks.lane_id
         JOIN statuses ON statuses.id = tasks.status_id
         JOIN actors ON actors.id = tasks.created_by
         LEFT JOIN actors AS assignees ON assignees.id = tasks.assignee_id
         LEFT JOIN projects ON projects.id = tasks.project_id
         ORDER BY page.rank, created_at, tasks.id"
    );

    (sql, parameters.0)
}

/// The values of the parameters. Each one has a number, so the order of the
/// parts of the SQL has no effect.
#[derive(Default)]
struct Parameters(Vec<Value>);

impl Parameters {
    /// Gives the name of the parameter.
    fn add(&mut self, value: impl Into<Value>) -> String {
        self.0.push(value.into());

        format!("?{}", self.0.len())
    }

    /// Gives a sub-query with the values.
    fn add_list<T: ToString>(&mut self, values: impl IntoIterator<Item = T>) -> String {
        let list = self.add(json_list(values));

        format!("(SELECT value FROM json_each({list}))")
    }

    /// Adds the condition that a column has one of the values. An empty list is
    /// no condition.
    fn add_one_of<T: ToString>(
        &mut self,
        conditions: &mut Vec<String>,
        column: &str,
        values: impl IntoIterator<Item = T, IntoIter: ExactSizeIterator>,
    ) {
        let values = values.into_iter();

        if values.len() > 0 {
            conditions.push(format!("{column} IN {}", self.add_list(values)));
        }
    }
}

/// The value that decides first, so that the lowest one is first:
/// `TaskOrder::place`.
fn rank(order: TaskOrder) -> String {
    let TaskOrder { sort, is_reversed } = order;
    let (column, highest_is_first) = match sort {
        TaskSort::Priority => ("priority", false),
        TaskSort::CreatedAt => ("created_at", false),
        TaskSort::UpdatedAt => ("updated_at", true),
        TaskSort::DueAt => ("due_at", false),
    };
    let sign = if highest_is_first == is_reversed {
        ""
    } else {
        "-"
    };

    match sort {
        TaskSort::DueAt => format!("ifnull({sign}{column}, {})", i64::MAX),
        TaskSort::Priority | TaskSort::CreatedAt | TaskSort::UpdatedAt => {
            format!("{sign}{column}")
        }
    }
}

fn after_place(parameters: &mut Parameters, rank: &str, after: TaskPlace) -> String {
    let TaskPlace {
        rank: last_rank,
        created_at,
        id,
    } = after;

    format!(
        "({rank}, created_at, id) > ({}, {}, {})",
        parameters.add(last_rank),
        parameters.add(created_at.unix_millis()),
        parameters.add(id.to_string())
    )
}

/// Finds the statuses of the tasks. A workspace has few of them, so this part
/// of a filter costs nothing for each task.
fn statuses(
    parameters: &mut Parameters,
    lanes: &[LaneId],
    filter: &TaskFilter,
    free_for: Option<ActorId>,
) -> String {
    let mut conditions = vec![format!("lane_id IN {}", parameters.add_list(lanes))];
    let types = filter.status_types.iter().map(|named| named.stored_name());

    parameters.add_one_of(&mut conditions, "type", types);
    parameters.add_one_of(&mut conditions, "id", &filter.statuses);

    if free_for.is_some() {
        conditions.push(format!("type NOT IN {}", closed_types()));
    }

    // The same conditions are also in `add_filter`, for the tasks.
    if matches!(filter.is_ready, Some((_, true))) {
        conditions.push(format!("type = {}", name(StatusType::Todo)));
    }

    if filter.waits_for_review == Some(true) {
        conditions.push(format!("type = {}", name(StatusType::Review)));
    }

    format!(
        "(SELECT id FROM statuses WHERE {})",
        conditions.join(" AND ")
    )
}

/// The rule of `TaskFilter::selects`, without the statuses.
fn add_filter(
    conditions: &mut Vec<String>,
    parameters: &mut Parameters,
    filter: &TaskFilter,
    readable_lanes: &[LaneId],
) {
    let TaskFilter {
        status_types: _,
        statuses: _,
        projects,
        parents,
        ancestors,
        labels,
        without_labels,
        assignees,
        sessions,
        is_held,
        priorities,
        created_at,
        updated_at,
        due_at,
        metadata,
        is_ready,
        is_blocked: must_be_blocked,
        waits_for_review,
    } = filter;

    parameters.add_one_of(conditions, "project_id", projects);
    parameters.add_one_of(conditions, "parent_id", parents);

    if !ancestors.is_empty() {
        let below = below(parameters, ancestors, readable_lanes);

        conditions.push(format!("id IN {below}"));
    }

    for group in labels {
        let has_label = has_label(parameters, group);

        conditions.push(has_label);
    }

    if !without_labels.is_empty() {
        let has_label = has_label(parameters, without_labels);

        conditions.push(format!("NOT {has_label}"));
    }

    parameters.add_one_of(conditions, "assignee_id", assignees);
    parameters.add_one_of(conditions, "assignee_session", sessions);
    conditions.extend(is_held.map(|is_held| is(is_held, "taken_at IS NOT NULL")));

    if !priorities.is_empty() {
        // A list in JSON would compare a number with a text.
        let numbers: Vec<_> = priorities
            .iter()
            .map(|priority| priority.rank().to_string())
            .collect();

        conditions.push(format!("priority IN ({})", numbers.join(", ")));
    }

    for (column, range) in [
        ("created_at", created_at),
        ("updated_at", updated_at),
        ("due_at", due_at),
    ] {
        let TimeRange { after, before } = range;
        let limits = [(">", after), ("<", before)];

        conditions.extend(limits.into_iter().filter_map(|(sign, limit)| {
            let limit = parameters.add((*limit)?.unix_millis());

            Some(format!("{column} {sign} {limit}"))
        }));
    }

    for (key, values) in metadata {
        let key = parameters.add(key.to_string());
        let values = parameters.add_list(values.iter().map(value_to_json));

        conditions.push(format!(
            "EXISTS (SELECT 1 FROM task_metadata
                     WHERE task_id = tasks.id AND key = {key} AND value IN {values})"
        ));
    }

    if let Some((actor, is_ready)) = is_ready {
        let is_todo = has_type(StatusType::Todo);
        let is_free = is_free(parameters, *actor);

        conditions.push(is(*is_ready, &format!("({is_todo} AND {is_free})")));
    }

    conditions.extend(must_be_blocked.map(|must| is(must, &is_blocked())));
    conditions.extend(waits_for_review.map(|must| {
        let is_review = has_type(StatusType::Review);

        is(must, &format!("({is_review} AND taken_at IS NULL)"))
    }));
}

/// No condition here gives `NULL`, so `NOT` selects all other tasks.
fn is(value: bool, condition: &str) -> String {
    if value {
        condition.to_owned()
    } else {
        format!("NOT {condition}")
    }
}

fn has_type(status_type: StatusType) -> String {
    let name = name(status_type);

    format!("status_id IN (SELECT id FROM statuses WHERE type = {name})")
}

fn has_label<'a>(
    parameters: &mut Parameters,
    labels: impl IntoIterator<Item = &'a trasker_domain::LabelId>,
) -> String {
    let labels = parameters.add_list(labels);

    format!(
        "EXISTS (SELECT 1 FROM task_labels
                 WHERE task_id = tasks.id AND label_id IN {labels})"
    )
}

/// The tasks at all levels below these ones. The caller can read the first ones.
fn below(parameters: &mut Parameters, tasks: &[TaskId], readable_lanes: &[LaneId]) -> String {
    let tasks = parameters.add_list(tasks);
    let readable = parameters.add_list(readable_lanes);

    format!(
        "(WITH RECURSIVE below (id, is_readable) AS (
            SELECT id, lane_id IN {readable} FROM tasks WHERE parent_id IN {tasks}
            UNION
            SELECT sub_tasks.id, sub_tasks.lane_id IN {readable}
            FROM below JOIN tasks AS sub_tasks ON sub_tasks.parent_id = below.id
            WHERE below.is_readable OR sub_tasks.lane_id IN {readable}
          )
          SELECT id FROM below)"
    )
}

/// The rule of `Task::is_free_for` for open tasks.
fn is_free(parameters: &mut Parameters, actor: ActorId) -> String {
    let actor = parameters.add(actor.to_string());
    let is_blocked = is_blocked();
    let has_open_sub_tasks = has_open_sub_tasks();

    format!(
        "(taken_at IS NULL AND (assignee_id IS NULL OR assignee_id = {actor})
          AND NOT {is_blocked} AND NOT {has_open_sub_tasks})"
    )
}

fn is_blocked() -> String {
    let blocks = name(RelationType::Blocks);
    let closed = closed_types();

    format!(
        "EXISTS (
            SELECT 1 FROM relations
            JOIN tasks AS blockers ON blockers.id = source_id
            JOIN statuses ON statuses.id = blockers.status_id
            WHERE target_id = tasks.id AND relations.type = {blocks}
                AND statuses.type NOT IN {closed}
         )"
    )
}

fn has_open_sub_tasks() -> String {
    let closed = closed_types();

    format!(
        "EXISTS (
            SELECT 1 FROM tasks AS sub_tasks
            JOIN statuses ON statuses.id = sub_tasks.status_id
            WHERE sub_tasks.parent_id = tasks.id AND statuses.type NOT IN {closed}
         )"
    )
}

/// The types of the closed statuses, as a list in SQL.
pub(super) fn closed_types() -> String {
    let closed: Vec<_> = StatusType::ALL
        .into_iter()
        .filter(|status_type| status_type.is_closed())
        .map(name)
        .collect();

    format!("({})", closed.join(", "))
}

/// Only for the fixed names of the tables. A text of a caller is always a
/// parameter.
fn name(value: impl StoredName) -> String {
    format!("'{}'", value.stored_name())
}
