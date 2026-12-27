use rusqlite::{
    Connection, OptionalExtension, Params, Row, params, params_from_iter, types::Value as SqlValue,
};
use serde_json::{Value, json};
use trasker_domain::{
    ActorId, Color, EventId, GrantId, HistoryId, LabelId, LaneId, LongText, Name, RelationId,
    ShortText, StatusId, TaskId, Timestamp, TokenId, WorkspaceId,
    access::{
        Actor, Grant, Handle, Scope, StoredActor, StoredToken, Token, Workspace, WorkspaceName,
    },
    events::{Cause, ContentHash, Event, EventNumber, SavedRequest, SentRequest, TaskOfLane},
    flow::{Lane, LaneKey, Status, StatusType, StoredLane, StoredStatus},
    work::{
        Assignment, ExternalRef, Hold, Label, Priority, Relation, RelationType, SavedTask,
        StoredLabel, StoredRelation, StoredTask, Task, TaskKey, TaskNumber, Title,
    },
};
use uuid::Uuid;

use super::{HasConnection, events};
use crate::{
    access::SecretHash,
    events::format::{self, StoredData},
    metadata,
    store::{
        EventSelection, LinkKind, LinkPlace, LinkSelection, ListedLink, ListedTask, OtherTask,
        Position, Reader, StoreError, TaskSelection,
    },
    stored_name::{StoredName, priority_from_number, priority_number, stored_scope},
};

/// Selects the values of tasks. A `WHERE` can follow it.
const TASKS: &str = "SELECT tasks.id, lanes.key AS lane_key, tasks.number, title,
        tasks.description, tasks.lane_id, status_id, statuses.type AS status_type, parent_id,
        priority, due_at, assignee_id, assignee_session, taken_at,
        tasks.origin, external_ref, created_by, created_at, updated_at, version,
        (SELECT json_group_array(label_id) FROM task_labels WHERE task_id = tasks.id) AS labels,
        (SELECT json_group_object(key, json(value)) FROM task_metadata
         WHERE task_id = tasks.id) AS metadata
     FROM tasks
     JOIN lanes ON lanes.id = tasks.lane_id
     JOIN statuses ON statuses.id = tasks.status_id";

/// Finds the page in the index `tasks_by_status` alone, and then loads only the
/// rows of the page.
///
/// `condition` can select fewer tasks. For one task with a condition, `SQLite`
/// reads each status only until it finds the first one.
fn page_of_tasks(condition: &str) -> String {
    format!(
        "WITH page AS MATERIALIZED (
        SELECT id FROM tasks
        WHERE status_id IN (
            SELECT id FROM statuses
            WHERE lane_id IN (SELECT value FROM json_each(?1))
                AND type IN (SELECT value FROM json_each(?2))
        ) AND (priority, created_at, id) > (?3, ?4, ?5)
        {condition}
        ORDER BY priority, created_at, id LIMIT ?6
     )
     SELECT tasks.id, lanes.key AS lane_key, tasks.number, title,
        tasks.description IS NOT NULL AS has_description, tasks.lane_id, status_id,
        statuses.name AS status_name, statuses.type AS status_type, priority, due_at,
        assignee_id, assignees.handle AS assignee, assignee_session, taken_at,
        tasks.origin, external_ref, created_by, actors.handle AS creator, created_at, updated_at,
        version,
        (SELECT json_group_array(json_array(labels.id, labels.name))
         FROM task_labels JOIN labels ON labels.id = label_id
         WHERE task_id = tasks.id) AS labels
     FROM page
     JOIN tasks ON tasks.id = page.id
     JOIN lanes ON lanes.id = tasks.lane_id
     JOIN statuses ON statuses.id = tasks.status_id
     JOIN actors ON actors.id = tasks.created_by
     LEFT JOIN actors AS assignees ON assignees.id = tasks.assignee_id
     ORDER BY priority, created_at, tasks.id"
    )
}

/// The rule of `Task::is_free_for` for open tasks. The type of the status is in
/// `page_of_tasks`. A test with random workspaces compares the two rules.
const IS_FREE: &str = "AND taken_at IS NULL AND (assignee_id IS NULL OR assignee_id = ?7)
        AND NOT EXISTS (
            SELECT 1 FROM relations
            JOIN tasks AS blockers ON blockers.id = source_id
            JOIN statuses ON statuses.id = blockers.status_id
            WHERE target_id = tasks.id AND relations.type = ?8
                AND statuses.type NOT IN (SELECT value FROM json_each(?9))
        )
        AND NOT EXISTS (
            SELECT 1 FROM tasks AS sub_tasks
            JOIN statuses ON statuses.id = sub_tasks.status_id
            WHERE sub_tasks.parent_id = tasks.id
                AND statuses.type NOT IN (SELECT value FROM json_each(?9))
        )";

/// The links of a task, in both directions. `UNION ALL` can add other types of
/// links with the same columns.
const LINKS: &str = "WITH links AS (
        SELECT id, type, TRUE AS is_source, target_id AS other_id, created_at
        FROM relations WHERE source_id = ?1
        UNION ALL
        SELECT id, type, FALSE, source_id, created_at
        FROM relations WHERE target_id = ?1
        UNION ALL
        SELECT id, 'sub_task_of', NULL, parent_id, created_at
        FROM tasks WHERE id = ?1 AND parent_id IS NOT NULL
        UNION ALL
        SELECT id, 'parent_of', NULL, id, created_at
        FROM tasks WHERE parent_id = ?1
     ), placed AS (
        SELECT links.type AS link_type, is_source, is_hidden,
            iif(is_hidden, 0, links.created_at) AS place_time,
            iif(is_hidden, format('%s-%020d %s', lanes.key, tasks.number, links.type), links.id)
                AS place_name,
            tasks.id, lanes.key AS lane_key, tasks.number, title, tasks.lane_id, status_id
        FROM links
        JOIN (SELECT *, lane_id NOT IN (SELECT value FROM json_each(?7)) AS is_hidden FROM tasks)
            AS tasks ON tasks.id = links.other_id
        JOIN lanes ON lanes.id = tasks.lane_id
     )
     SELECT placed.*, statuses.name AS status_name, statuses.type AS status_type
     FROM placed
     JOIN statuses ON statuses.id = status_id
     WHERE (is_hidden, place_time, place_name) > (?2, ?3, ?4)
        AND NOT (is_hidden AND link_type = ?6)
     ORDER BY is_hidden, place_time, place_name LIMIT ?5";

/// Finds the open sub-tasks of a task. The second parameter has the types of
/// closed statuses. `TASKS` can follow it.
const OPEN_BELOW: &str = "WITH RECURSIVE below (id, depth) AS (
        SELECT tasks.id, 1 FROM tasks JOIN statuses ON statuses.id = status_id
        WHERE parent_id = ?1 AND type NOT IN (SELECT value FROM json_each(?2))
        UNION ALL
        SELECT tasks.id, depth + 1 FROM below
        JOIN tasks ON parent_id = below.id
        JOIN statuses ON statuses.id = status_id
        WHERE type NOT IN (SELECT value FROM json_each(?2))
     )";

/// Selects the values of events. A `WHERE` can follow it.
pub(super) const EVENTS: &str =
    "SELECT number, format_version, id, occurred_at, actor_id, session, token_id,
        token_kind, type, subject_id, lanes, changes, caused_by, request_id
     FROM events";

impl<T: HasConnection> Reader for T {
    fn position(&self) -> Result<Position, StoreError> {
        let position = one(
            self.connection(),
            "SELECT history_id, (SELECT max(number) FROM events) AS event FROM store",
            [],
            |row| {
                let event: Option<i64> = row.get("event")?;

                Ok(Position {
                    history: HistoryId::new(uuid(row, "history_id")?),
                    event: event.map_or(EventNumber::START, EventNumber::new),
                })
            },
        )?;

        position.ok_or(StoreError::NotAStore)
    }

    fn workspace(&self) -> Result<Option<Workspace>, StoreError> {
        one(
            self.connection(),
            "SELECT id, name FROM workspace",
            [],
            |row| {
                Ok(Workspace::from_stored(
                    WorkspaceId::new(uuid(row, "id")?),
                    checked(row, "name", |name| WorkspaceName::new(name).ok())?,
                ))
            },
        )
    }

    fn actor(&self, id: ActorId) -> Result<Option<Actor>, StoreError> {
        one(
            self.connection(),
            "SELECT id, handle, display_name, kind, origin, state FROM actors WHERE id = ?1",
            params![id.to_string()],
            actor,
        )
    }

    fn actor_by_handle(&self, handle: &Handle) -> Result<Option<Actor>, StoreError> {
        one(
            self.connection(),
            "SELECT id, handle, display_name, kind, origin, state FROM actors WHERE handle = ?1",
            params![handle.as_str()],
            actor,
        )
    }

    fn grants(&self, actor: ActorId) -> Result<Vec<Grant>, StoreError> {
        many(
            self.connection(),
            "SELECT id, actor_id, level, scope, lane_id FROM grants WHERE actor_id = ?1 ORDER BY id",
            params![actor.to_string()],
            |row| {
                let lane = optional_uuid(row, "lane_id")?.map(LaneId::new);

                Ok(Grant::from_stored(
                    GrantId::new(uuid(row, "id")?),
                    ActorId::new(uuid(row, "actor_id")?),
                    named(row, "level")?,
                    checked(row, "scope", |name| stored_scope(&name, lane))?,
                ))
            },
        )
    }

    fn token_by_hash(&self, hash: &SecretHash) -> Result<Option<Token>, StoreError> {
        one(
            self.connection(),
            "SELECT id, name, actor_id, kind, created_at, expires_at, revoked_at
             FROM tokens WHERE secret_hash = ?1",
            params![hash.as_bytes()],
            |row| {
                let time = |column| -> Result<_, StoreError> {
                    let millis: Option<i64> = row.get(column)?;

                    Ok(millis.map(Timestamp::from_unix_millis))
                };

                Ok(Token::from_stored(StoredToken {
                    id: TokenId::new(uuid(row, "id")?),
                    name: checked(row, "name", |name| Name::new(name).ok())?,
                    actor: ActorId::new(uuid(row, "actor_id")?),
                    kind: named(row, "kind")?,
                    created_at: Timestamp::from_unix_millis(row.get("created_at")?),
                    expires_at: time("expires_at")?,
                    revoked_at: time("revoked_at")?,
                }))
            },
        )
    }

    fn label(&self, id: LabelId) -> Result<Option<Label>, StoreError> {
        one(
            self.connection(),
            "SELECT id, lane_id, name, color, description, is_archived FROM labels WHERE id = ?1",
            params![id.to_string()],
            label,
        )
    }

    fn labels(&self) -> Result<Vec<Label>, StoreError> {
        many(
            self.connection(),
            "SELECT id, lane_id, name, color, description, is_archived FROM labels ORDER BY id",
            [],
            label,
        )
    }

    fn lane(&self, id: LaneId) -> Result<Option<Lane>, StoreError> {
        one(
            self.connection(),
            "SELECT id, key, name, description, default_status_id FROM lanes WHERE id = ?1",
            params![id.to_string()],
            lane,
        )
    }

    fn lane_by_key(&self, key: &LaneKey) -> Result<Option<Lane>, StoreError> {
        one(
            self.connection(),
            "SELECT id, key, name, description, default_status_id FROM lanes WHERE key = ?1",
            params![key.as_str()],
            lane,
        )
    }

    fn lanes(&self) -> Result<Vec<Lane>, StoreError> {
        many(
            self.connection(),
            "SELECT id, key, name, description, default_status_id FROM lanes ORDER BY key",
            [],
            lane,
        )
    }

    fn lane_statuses(&self, lane: LaneId) -> Result<Vec<Status>, StoreError> {
        many(
            self.connection(),
            "SELECT id, lane_id, name, type, position FROM statuses
             WHERE lane_id = ?1 ORDER BY position, id",
            params![lane.to_string()],
            |row| {
                Ok(Status::from_stored(StoredStatus {
                    id: StatusId::new(uuid(row, "id")?),
                    lane: LaneId::new(uuid(row, "lane_id")?),
                    name: checked(row, "name", |name| Name::new(name).ok())?,
                    status_type: named(row, "type")?,
                    position: row.get("position")?,
                }))
            },
        )
    }

    fn next_task_number(&self, lane: LaneId) -> Result<TaskNumber, StoreError> {
        let number = one(
            self.connection(),
            "SELECT next_task_number FROM lanes WHERE id = ?1",
            params![lane.to_string()],
            |row| task_number(row, "next_task_number"),
        )?;

        number.ok_or_else(|| StoreError::Damaged(format!("the lane {lane} is missing")))
    }

    fn task(&self, id: TaskId) -> Result<Option<SavedTask>, StoreError> {
        one(
            self.connection(),
            &format!("{TASKS} WHERE tasks.id = ?1"),
            params![id.to_string()],
            task,
        )
    }

    fn task_by_key(&self, key: &TaskKey) -> Result<Option<SavedTask>, StoreError> {
        one(
            self.connection(),
            &format!(
                "{TASKS} WHERE tasks.id = (
                    SELECT task_id FROM task_keys JOIN lanes ON lanes.id = task_keys.lane_id
                    WHERE lanes.key = ?1 AND task_keys.number = ?2
                 )"
            ),
            params![key.lane().as_str(), key.number().get()],
            task,
        )
    }

    fn tasks_by_keys(&self, keys: &[TaskKey]) -> Result<Vec<TaskOfLane>, StoreError> {
        let keys = keys
            .iter()
            .map(|key| json!([key.lane().as_str(), key.number().get()]))
            .collect::<Value>()
            .to_string();

        many(
            self.connection(),
            // With a join, SQLite reads all tasks to find the rows of a view.
            "SELECT tasks.id, tasks.lane_id
             FROM json_each(?1) AS keys
             JOIN lanes ON lanes.key = keys.value ->> 0
             JOIN tasks ON tasks.id = (
                SELECT task_id FROM task_keys
                WHERE task_keys.lane_id = lanes.id AND task_keys.number = keys.value ->> 1
             )
             ORDER BY keys.key",
            params![keys],
            |row| {
                Ok(TaskOfLane {
                    task: TaskId::new(uuid(row, "id")?),
                    lane: LaneId::new(uuid(row, "lane_id")?),
                })
            },
        )
    }

    fn task_by_external_ref(
        &self,
        external_ref: &ExternalRef,
    ) -> Result<Option<TaskId>, StoreError> {
        one(
            self.connection(),
            "SELECT id FROM tasks WHERE external_ref = ?1",
            params![external_ref.as_str()],
            |row| Ok(TaskId::new(uuid(row, "id")?)),
        )
    }

    fn tasks(&self, selection: &TaskSelection<'_>) -> Result<Vec<ListedTask>, StoreError> {
        let TaskSelection {
            lanes,
            status_types,
            free_for,
            after,
            limit,
        } = *selection;
        // A closed task is never free.
        let status_types = status_types
            .iter()
            .filter(|status_type| free_for.is_none() || !status_type.is_closed());
        // No task has the priority 0, so all tasks come after this place.
        let (priority, created_at, id) = after.map_or((0, 0, String::new()), |place| {
            (
                priority_number(place.priority()),
                place.created_at().unix_millis(),
                place.id().to_string(),
            )
        });

        let mut values: Vec<SqlValue> = vec![
            json_list(lanes).into(),
            json_list(status_types.map(|status| status.stored_name())).into(),
            priority.into(),
            created_at.into(),
            id.into(),
            limit.into(),
        ];
        let mut condition = "";

        if let Some(actor) = free_for {
            condition = IS_FREE;
            values.extend([
                actor.to_string().into(),
                RelationType::Blocks.stored_name().to_owned().into(),
                closed_types().into(),
            ]);
        }

        many(
            self.connection(),
            &page_of_tasks(condition),
            params_from_iter(values),
            listed_task,
        )
    }

    fn open_sub_tasks(&self, task: TaskId) -> Result<Vec<SavedTask>, StoreError> {
        many(
            self.connection(),
            &format!(
                "{OPEN_BELOW} {TASKS} JOIN below ON below.id = tasks.id
                 ORDER BY depth, created_at, tasks.id"
            ),
            params![task.to_string(), closed_types()],
            self::task,
        )
    }

    fn open_sub_task_ids(&self, task: TaskId) -> Result<Vec<TaskId>, StoreError> {
        many(
            self.connection(),
            "SELECT tasks.id FROM tasks JOIN statuses ON statuses.id = status_id
             WHERE parent_id = ?1 AND type NOT IN (SELECT value FROM json_each(?2))
             ORDER BY tasks.id",
            params![task.to_string(), closed_types()],
            |row| Ok(TaskId::new(uuid(row, "id")?)),
        )
    }

    fn parents_above(&self, task: TaskId) -> Result<Vec<(TaskId, TaskId)>, StoreError> {
        many(
            self.connection(),
            "WITH RECURSIVE above (id, parent_id) AS (
                SELECT id, parent_id FROM tasks WHERE id = ?1
                UNION
                SELECT tasks.id, tasks.parent_id FROM tasks JOIN above ON tasks.id = above.parent_id
             )
             SELECT id, parent_id FROM above WHERE parent_id IS NOT NULL",
            params![task.to_string()],
            |row| {
                Ok((
                    TaskId::new(uuid(row, "id")?),
                    TaskId::new(uuid(row, "parent_id")?),
                ))
            },
        )
    }

    fn relations(&self, task: TaskId) -> Result<Vec<Relation>, StoreError> {
        many(
            self.connection(),
            "SELECT id, type, source_id, target_id, created_at FROM relations
             WHERE source_id = ?1 OR target_id = ?1 ORDER BY created_at, id",
            params![task.to_string()],
            relation,
        )
    }

    fn mentions_of(&self, task: TaskId) -> Result<Vec<(Relation, LaneId)>, StoreError> {
        many(
            self.connection(),
            "SELECT relations.id, type, source_id, target_id, relations.created_at, tasks.lane_id
             FROM relations JOIN tasks ON tasks.id = target_id
             WHERE source_id = ?1 AND type = ?2 ORDER BY relations.created_at, relations.id",
            params![task.to_string(), RelationType::Mentions.stored_name()],
            |row| Ok((relation(row)?, LaneId::new(uuid(row, "lane_id")?))),
        )
    }

    fn blocks_after(&self, task: TaskId) -> Result<Vec<(TaskId, TaskId)>, StoreError> {
        many(
            self.connection(),
            // `UNION` stops at a task that it already found.
            "WITH RECURSIVE later (id) AS (
                SELECT ?1
                UNION
                SELECT target_id FROM relations JOIN later ON source_id = later.id
                WHERE type = ?2
             )
             SELECT source_id, target_id FROM relations JOIN later ON source_id = later.id
             WHERE type = ?2 ORDER BY source_id, target_id",
            params![task.to_string(), RelationType::Blocks.stored_name()],
            |row| {
                Ok((
                    TaskId::new(uuid(row, "source_id")?),
                    TaskId::new(uuid(row, "target_id")?),
                ))
            },
        )
    }

    fn blockers(&self, task: TaskId) -> Result<Vec<(TaskId, StatusType)>, StoreError> {
        many(
            self.connection(),
            "SELECT source_id, statuses.type AS status_type FROM relations
             JOIN tasks ON tasks.id = source_id
             JOIN statuses ON statuses.id = tasks.status_id
             WHERE target_id = ?1 AND relations.type = ?2 ORDER BY source_id",
            params![task.to_string(), RelationType::Blocks.stored_name()],
            |row| {
                Ok((
                    TaskId::new(uuid(row, "source_id")?),
                    named(row, "status_type")?,
                ))
            },
        )
    }

    fn links(&self, selection: &LinkSelection<'_>) -> Result<Vec<ListedLink>, StoreError> {
        let LinkSelection {
            task,
            readable_lanes,
            after,
            limit,
        } = *selection;
        let (is_hidden, time, name) = after.map_or((false, i64::MIN, ""), |place| {
            (place.is_hidden, place.time, place.name.as_str())
        });

        many(
            self.connection(),
            LINKS,
            params![
                task.to_string(),
                is_hidden,
                time,
                name,
                limit,
                RelationType::Mentions.stored_name(),
                json_list(readable_lanes),
            ],
            listed_link,
        )
    }

    fn request(&self, actor: ActorId, id: &Name) -> Result<Option<SavedRequest>, StoreError> {
        one(
            self.connection(),
            "SELECT content_hash, result_id, saved_at FROM requests
             WHERE actor_id = ?1 AND request_id = ?2",
            params![actor.to_string(), id.as_str()],
            |row| {
                Ok(SavedRequest {
                    actor,
                    sent: SentRequest {
                        id: id.clone(),
                        content: ContentHash::new(row.get("content_hash")?),
                    },
                    result: uuid(row, "result_id")?,
                    saved_at: Timestamp::from_unix_millis(row.get("saved_at")?),
                })
            },
        )
    }

    fn events_after(&self, after: EventNumber, limit: u32) -> Result<Vec<Event>, StoreError> {
        many(
            self.connection(),
            &format!("{EVENTS} WHERE number > ?1 ORDER BY number LIMIT ?2"),
            params![after.get(), limit],
            event,
        )
    }

    fn events(&self, selection: &EventSelection<'_>) -> Result<Vec<Event>, StoreError> {
        let (sql, values) = events::query(selection);

        many(self.connection(), &sql, params_from_iter(values), event)
    }

    fn task_events_after(
        &self,
        task: TaskId,
        after: EventNumber,
    ) -> Result<Vec<Event>, StoreError> {
        many(
            self.connection(),
            &format!("{EVENTS} WHERE subject_id = ?1 AND number > ?2 ORDER BY number"),
            params![task.to_string(), after.get()],
            event,
        )
    }
}

fn actor(row: &Row<'_>) -> Result<Actor, StoreError> {
    Ok(Actor::from_stored(StoredActor {
        id: ActorId::new(uuid(row, "id")?),
        handle: checked(row, "handle", |handle| Handle::new(handle).ok())?,
        display_name: checked(row, "display_name", |name| Name::new(name).ok())?,
        kind: named(row, "kind")?,
        origin: named(row, "origin")?,
        state: named(row, "state")?,
    }))
}

fn label(row: &Row<'_>) -> Result<Label, StoreError> {
    let color: Option<String> = row.get("color")?;

    Ok(Label::from_stored(StoredLabel {
        id: LabelId::new(uuid(row, "id")?),
        scope: optional_uuid(row, "lane_id")?
            .map_or(Scope::Workspace, |lane| Scope::Lane(LaneId::new(lane))),
        name: checked(row, "name", |name| Name::new(name).ok())?,
        color: color
            .map(|text| Color::new(text).map_err(|_| damaged("color")))
            .transpose()?,
        description: optional_text(row, "description")?,
        is_archived: row.get("is_archived")?,
    }))
}

fn lane(row: &Row<'_>) -> Result<Lane, StoreError> {
    Ok(Lane::from_stored(StoredLane {
        id: LaneId::new(uuid(row, "id")?),
        key: checked(row, "key", |key| LaneKey::new(key).ok())?,
        name: checked(row, "name", |name| Name::new(name).ok())?,
        description: optional_text(row, "description")?,
        default_status: StatusId::new(uuid(row, "default_status_id")?),
    }))
}

fn task(row: &Row<'_>) -> Result<SavedTask, StoreError> {
    let lane_key = checked(row, "lane_key", |key| LaneKey::new(key).ok())?;
    let description: Option<String> = row.get("description")?;
    let due_at: Option<i64> = row.get("due_at")?;

    Ok(SavedTask {
        task: Task::from_stored(StoredTask {
            id: TaskId::new(uuid(row, "id")?),
            key: TaskKey::new(lane_key, task_number(row, "number")?),
            title: checked(row, "title", |title| Title::new(title).ok())?,
            description: description
                .map(|text| LongText::new(text).map_err(|_| damaged("description")))
                .transpose()?,
            lane: LaneId::new(uuid(row, "lane_id")?),
            status: StatusId::new(uuid(row, "status_id")?),
            status_type: named(row, "status_type")?,
            parent: optional_uuid(row, "parent_id")?.map(TaskId::new),
            priority: priority(row)?,
            labels: checked(row, "labels", |ids| {
                let ids: Vec<Uuid> = serde_json::from_str(&ids).ok()?;

                Some(ids.into_iter().map(LabelId::new).collect())
            })?,
            due_at: due_at.map(Timestamp::from_unix_millis),
            assignment: assignment(row)?,
            origin: named(row, "origin")?,
            external_ref: optional_text(row, "external_ref")?,
            metadata: checked(row, "metadata", |values| {
                metadata::from_json(serde_json::from_str(&values).ok()?)
            })?,
            created_by: ActorId::new(uuid(row, "created_by")?),
            created_at: Timestamp::from_unix_millis(row.get("created_at")?),
            updated_at: Timestamp::from_unix_millis(row.get("updated_at")?),
        }),
        version: EventNumber::new(row.get("version")?),
    })
}

fn listed_task(row: &Row<'_>) -> Result<ListedTask, StoreError> {
    let lane_key = checked(row, "lane_key", |key| LaneKey::new(key).ok())?;
    let due_at: Option<i64> = row.get("due_at")?;

    Ok(ListedTask {
        id: TaskId::new(uuid(row, "id")?),
        key: TaskKey::new(lane_key, task_number(row, "number")?),
        title: checked(row, "title", |title| Title::new(title).ok())?,
        has_description: row.get("has_description")?,
        lane: LaneId::new(uuid(row, "lane_id")?),
        status: StatusId::new(uuid(row, "status_id")?),
        status_name: checked(row, "status_name", |name| Name::new(name).ok())?,
        status_type: named(row, "status_type")?,
        priority: priority(row)?,
        labels: checked(row, "labels", |labels| {
            let labels: Vec<(Uuid, String)> = serde_json::from_str(&labels).ok()?;

            labels
                .into_iter()
                .map(|(id, name)| Some((LabelId::new(id), Name::new(name).ok()?)))
                .collect()
        })?,
        due_at: due_at.map(Timestamp::from_unix_millis),
        assignment: match assignment(row)? {
            Some(assignment) => {
                let handle = checked(row, "assignee", |handle| Handle::new(handle).ok())?;

                Some((handle, assignment))
            }
            None => None,
        },
        origin: named(row, "origin")?,
        external_ref: optional_text(row, "external_ref")?,
        created_by: ActorId::new(uuid(row, "created_by")?),
        creator: checked(row, "creator", |handle| Handle::new(handle).ok())?,
        created_at: Timestamp::from_unix_millis(row.get("created_at")?),
        updated_at: Timestamp::from_unix_millis(row.get("updated_at")?),
        version: EventNumber::new(row.get("version")?),
    })
}

fn relation(row: &Row<'_>) -> Result<Relation, StoreError> {
    Ok(Relation::from_stored(StoredRelation {
        id: RelationId::new(uuid(row, "id")?),
        relation_type: named(row, "type")?,
        source: TaskId::new(uuid(row, "source_id")?),
        target: TaskId::new(uuid(row, "target_id")?),
        created_at: Timestamp::from_unix_millis(row.get("created_at")?),
    }))
}

/// The names of the links to a parent are only in `LINKS`.
fn link_kind(row: &Row<'_>) -> Result<LinkKind, StoreError> {
    let name: String = row.get("link_type")?;

    Ok(match name.as_str() {
        "sub_task_of" => LinkKind::SubTaskOf,
        "parent_of" => LinkKind::ParentOf,
        _ => LinkKind::Relation {
            relation_type: named(row, "link_type")?,
            is_source: row.get("is_source")?,
        },
    })
}

fn closed_types() -> String {
    let closed = StatusType::ALL
        .into_iter()
        .filter(|status_type| status_type.is_closed());

    json_list(closed.map(StoredName::stored_name))
}

fn listed_link(row: &Row<'_>) -> Result<ListedLink, StoreError> {
    let lane_key = checked(row, "lane_key", |key| LaneKey::new(key).ok())?;

    Ok(ListedLink {
        place: LinkPlace {
            is_hidden: row.get("is_hidden")?,
            time: row.get("place_time")?,
            name: row.get("place_name")?,
        },
        kind: link_kind(row)?,
        other: OtherTask {
            id: TaskId::new(uuid(row, "id")?),
            key: TaskKey::new(lane_key, task_number(row, "number")?),
            title: checked(row, "title", |title| Title::new(title).ok())?,
            lane: LaneId::new(uuid(row, "lane_id")?),
            status: StatusId::new(uuid(row, "status_id")?),
            status_name: checked(row, "status_name", |name| Name::new(name).ok())?,
            status_type: named(row, "status_type")?,
        },
    })
}

fn assignment(row: &Row<'_>) -> Result<Option<Assignment>, StoreError> {
    let Some(assignee) = optional_uuid(row, "assignee_id")? else {
        return Ok(None);
    };
    let taken_at: Option<i64> = row.get("taken_at")?;
    let session = optional_text(row, "assignee_session")?;

    Ok(Some(Assignment {
        assignee: ActorId::new(assignee),
        hold: taken_at.map(|taken_at| Hold {
            session,
            taken_at: Timestamp::from_unix_millis(taken_at),
        }),
    }))
}

fn priority(row: &Row<'_>) -> Result<Priority, StoreError> {
    priority_from_number(row.get("priority")?).ok_or_else(|| damaged("priority"))
}

/// A list of texts as one value of a query, for `json_each`.
pub(super) fn json_list<T: ToString>(values: impl IntoIterator<Item = T>) -> String {
    values
        .into_iter()
        .map(|value| Value::from(value.to_string()))
        .collect::<Value>()
        .to_string()
}

fn task_number(row: &Row<'_>, column: &'static str) -> Result<TaskNumber, StoreError> {
    TaskNumber::new(row.get(column)?).ok_or_else(|| damaged(column))
}

fn event(row: &Row<'_>) -> Result<Event, StoreError> {
    let number = row.get("number")?;
    let token = match optional_uuid(row, "token_id")? {
        Some(id) => Some((TokenId::new(id), named(row, "token_kind")?)),
        None => None,
    };
    let stored = StoredData {
        event_type: row.get("type")?,
        subject: uuid(row, "subject_id")?,
        lanes: checked(row, "lanes", |lanes| serde_json::from_str(&lanes).ok())?,
        changes: row.get("changes")?,
    };
    let data = format::decode(row.get("format_version")?, &stored)
        .map_err(|error| StoreError::Damaged(format!("event {number}: {error}")))?;

    Ok(Event {
        number: EventNumber::new(number),
        id: EventId::new(uuid(row, "id")?),
        occurred_at: Timestamp::from_unix_millis(row.get("occurred_at")?),
        cause: Cause {
            actor: ActorId::new(uuid(row, "actor_id")?),
            session: optional_text(row, "session")?,
            token,
            caused_by: optional_uuid(row, "caused_by")?.map(EventId::new),
            request_id: optional_text(row, "request_id")?,
        },
        data,
    })
}

fn one<T>(
    connection: &Connection,
    sql: &str,
    values: impl Params,
    read: impl FnOnce(&Row<'_>) -> Result<T, StoreError>,
) -> Result<Option<T>, StoreError> {
    connection
        .prepare_cached(sql)?
        .query_row(values, |row| Ok(read(row)))
        .optional()?
        .transpose()
}

fn many<T>(
    connection: &Connection,
    sql: &str,
    values: impl Params,
    read: impl Fn(&Row<'_>) -> Result<T, StoreError>,
) -> Result<Vec<T>, StoreError> {
    connection
        .prepare_cached(sql)?
        .query_map(values, |row| Ok(read(row)))?
        .map(|row| row?)
        .collect()
}

fn uuid(row: &Row<'_>, column: &'static str) -> Result<Uuid, StoreError> {
    checked(row, column, |text| Uuid::try_parse(&text).ok())
}

fn optional_uuid(row: &Row<'_>, column: &'static str) -> Result<Option<Uuid>, StoreError> {
    let text: Option<String> = row.get(column)?;

    text.map(|text| Uuid::try_parse(&text).map_err(|_| damaged(column)))
        .transpose()
}

fn named<T: StoredName>(row: &Row<'_>, column: &'static str) -> Result<T, StoreError> {
    checked(row, column, |name| T::from_stored_name(&name))
}

fn optional_text<const MAX: usize>(
    row: &Row<'_>,
    column: &'static str,
) -> Result<Option<ShortText<MAX>>, StoreError> {
    let text: Option<String> = row.get(column)?;

    text.map(|text| ShortText::new(text).map_err(|_| damaged(column)))
        .transpose()
}

fn checked<T>(
    row: &Row<'_>,
    column: &'static str,
    convert: impl FnOnce(String) -> Option<T>,
) -> Result<T, StoreError> {
    convert(row.get(column)?).ok_or_else(|| damaged(column))
}

fn damaged(column: &str) -> StoreError {
    StoreError::Damaged(format!("the column {column} has a wrong value"))
}
