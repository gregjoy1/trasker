use rusqlite::{Connection, OptionalExtension, Params, Row, params, params_from_iter};
use serde_json::{Value, json};
use trasker_domain::{
    ActorId, ArtifactId, Color, CommentId, EventId, GrantId, HistoryId, LabelId, LaneId, LongText,
    Name, ProjectId, RelationId, ShortText, StatusId, TaskId, Timestamp, TokenId, WorkspaceId,
    access::{
        Actor, Grant, Handle, Level, Scope, StoredActor, StoredGrant, StoredToken, Token,
        Workspace, WorkspaceName,
    },
    collaboration::{
        Artifact, ArtifactParent, Comment, FileHash, LastReply, Question, QuestionState,
        StoredArtifact, StoredComment,
    },
    events::{
        Cause, ContentHash, Event, EventNumber, EventType, SavedRequest, SentRequest, TaskOfLane,
    },
    flow::{Lane, LaneKey, Status, StatusType, StoredLane, StoredStatus},
    planning::{Project, StoredProject},
    work::{
        Assignment, Description, ExternalRef, Hold, Label, Obstacles, Priority, Relation,
        RelationType, SavedTask, StoredLabel, StoredRelation, StoredTask, Task, TaskKey,
        TaskNumber, Title,
    },
};
use uuid::Uuid;

use super::{HasConnection, events, search, tasks};
use crate::{
    access::SecretHash,
    events::format::{self, MENTIONED_ACTOR, StoredData, relation},
    metadata,
    store::{
        ArtifactSelection, ArtifactWork, CommentSelection, EventSelection, LinkKind, LinkPlace,
        LinkSelection, ListedArtifact, ListedComment, ListedGrant, ListedLink, ListedTask,
        MentionSelection, OtherTask, Position, QuestionSelection, QuestionWaitSelection, Reader,
        SearchPlace, SearchResult, SearchSelection, SearchedId, StoreError, TaskSelection,
        TokenSelection, WaitSelection, WaitingMention, WaitingQuestion, WaitingTask,
    },
    stored_name::{StoredContent, StoredName, scope_name, stored_artifact_parent, stored_scope},
};

/// Selects the values of actors. A `WHERE` can follow it.
const ACTORS: &str = "SELECT id, handle, display_name, kind, origin, state FROM actors";

/// Selects the values of tokens. A `WHERE` can follow it.
const TOKENS: &str = "SELECT id, name, actor_id, kind, created_at, expires_at, revoked_at
     FROM tokens";

/// Selects the values of labels. A `WHERE` can follow it.
const LABELS: &str = "SELECT id, lane_id, name, color, description, is_archived FROM labels";

/// Selects the values of projects. A `WHERE` can follow it.
const PROJECTS: &str = "SELECT id, name, description, status, target_at, is_archived FROM projects";

/// Selects the values of lanes. A `WHERE` can follow it.
const LANES: &str = "SELECT id, key, name, description, default_status_id, is_archived
     FROM lanes";

/// Selects the values of statuses. A `WHERE` can follow it.
const STATUSES: &str = "SELECT id, lane_id, name, type, position, color, description, is_archived
     FROM statuses";

/// Selects the values of grants. A `WHERE` can follow it.
const LISTED_GRANTS: &str = "SELECT grants.id, actor_id, level, scope, lane_id, project_id,
        is_revoked, actors.handle, lanes.key AS lane_key, projects.name AS project_name
     FROM grants
     JOIN actors ON actors.id = actor_id
     LEFT JOIN lanes ON lanes.id = lane_id
     LEFT JOIN projects ON projects.id = project_id";

/// Selects the values of tasks. A `WHERE` can follow it.
const TASKS: &str = "SELECT tasks.id, lanes.key AS lane_key, tasks.number, title,
        tasks.description, description_origin, tasks.lane_id, status_id, statuses.type AS status_type, parent_id,
        project_id,
        priority, due_at, assignee_id, assignee_session, taken_at,
        tasks.origin, external_ref, created_by, created_at, updated_at, version,
        (SELECT json_group_array(label_id) FROM task_labels WHERE task_id = tasks.id) AS labels,
        (SELECT json_group_object(key, json(value)) FROM task_metadata
         WHERE task_id = tasks.id) AS metadata
     FROM tasks
     JOIN lanes ON lanes.id = tasks.lane_id
     JOIN statuses ON statuses.id = tasks.status_id";

/// Selects the values of comments. A `WHERE` can follow it.
const COMMENTS: &str = "SELECT comments.id, comments.task_id, comments.parent_id, comments.body,
        comments.author_id, comments.origin, comments.created_at, comments.edited_at,
        comments.asked_id, comments.asked_session, comments.question_state, comments.answer_id,
        authors.handle AS author, lanes.key AS lane_key, tasks.number, asked.handle AS asked,
        last.id AS last_id, last.author_id AS last_author_id, last.created_at AS last_created_at,
        repliers.handle AS last_replier
     FROM comments
     JOIN actors AS authors ON authors.id = comments.author_id
     JOIN tasks ON tasks.id = comments.task_id
     JOIN lanes ON lanes.id = tasks.lane_id
     LEFT JOIN actors AS asked ON asked.id = comments.asked_id
     LEFT JOIN comments AS last ON last.id = comments.last_reply_id
     LEFT JOIN actors AS repliers ON repliers.id = last.author_id";

/// Selects the values of artifacts. A `WHERE` can follow it.
const ARTIFACTS: &str = "SELECT artifacts.id, artifacts.task_id, artifacts.comment_id,
        artifacts.project_id, artifacts.title, artifacts.uri, artifacts.file_name,
        artifacts.media_type, artifacts.size, artifacts.content_hash, artifacts.usage, artifacts.kind,
        artifacts.origin, artifacts.replaces_id, artifacts.created_by, artifacts.created_at,
        artifacts.is_archived, actors.handle, tasks.lane_id, lanes.key AS lane_key, tasks.number,
        projects.name AS project_name
     FROM artifacts
     JOIN actors ON actors.id = artifacts.created_by
     LEFT JOIN tasks ON tasks.id = artifacts.task_id
     LEFT JOIN lanes ON lanes.id = tasks.lane_id
     LEFT JOIN projects ON projects.id = artifacts.project_id";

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
            tasks.id, lanes.key AS lane_key, tasks.number, title, status_id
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
            &format!("{ACTORS} WHERE id = ?1"),
            params![id.to_string()],
            actor,
        )
    }

    fn actor_by_handle(&self, handle: &Handle) -> Result<Option<Actor>, StoreError> {
        one(
            self.connection(),
            &format!("{ACTORS} WHERE handle = ?1"),
            params![handle.as_str()],
            actor,
        )
    }

    fn actors_by_handles(&self, handles: &[Handle]) -> Result<Vec<ActorId>, StoreError> {
        let handles = handles
            .iter()
            .map(Handle::as_str)
            .collect::<Value>()
            .to_string();

        many(
            self.connection(),
            "SELECT actors.id
             FROM json_each(?1) AS handles
             JOIN actors ON actors.handle = handles.value
             ORDER BY handles.key",
            params![handles],
            |row| Ok(ActorId::new(uuid(row, "id")?)),
        )
    }

    fn actors(&self, after: Option<&str>, limit: u32) -> Result<Vec<Actor>, StoreError> {
        many(
            self.connection(),
            // Each handle comes after the empty text.
            &format!("{ACTORS} WHERE handle > ?1 ORDER BY handle LIMIT ?2"),
            params![after.unwrap_or_default(), limit],
            actor,
        )
    }

    fn grants(&self, actor: ActorId) -> Result<Vec<Grant>, StoreError> {
        many(
            self.connection(),
            "SELECT id, actor_id, level, scope, lane_id, project_id, is_revoked FROM grants
             WHERE actor_id = ?1 AND NOT is_revoked ORDER BY id",
            params![actor.to_string()],
            grant,
        )
    }

    fn grant(&self, id: GrantId) -> Result<Option<ListedGrant>, StoreError> {
        one(
            self.connection(),
            &format!("{LISTED_GRANTS} WHERE grants.id = ?1"),
            params![id.to_string()],
            listed_grant,
        )
    }

    fn all_grants(&self) -> Result<Vec<ListedGrant>, StoreError> {
        many(
            self.connection(),
            &format!("{LISTED_GRANTS} WHERE NOT is_revoked ORDER BY grants.id"),
            [],
            listed_grant,
        )
    }

    fn token_by_hash(&self, hash: &SecretHash) -> Result<Option<Token>, StoreError> {
        one(
            self.connection(),
            &format!("{TOKENS} WHERE secret_hash = ?1"),
            params![hash.as_bytes()],
            token,
        )
    }

    fn token(&self, id: TokenId) -> Result<Option<Token>, StoreError> {
        one(
            self.connection(),
            &format!("{TOKENS} WHERE id = ?1"),
            params![id.to_string()],
            token,
        )
    }

    fn tokens(&self, selection: &TokenSelection) -> Result<Vec<Token>, StoreError> {
        let TokenSelection {
            actor,
            after,
            limit,
        } = selection;
        let (created_at, id) = after.unzip();

        many(
            self.connection(),
            &format!(
                "{TOKENS}
                 WHERE (?1 IS NULL OR actor_id = ?1)
                 AND (?2 IS NULL OR (created_at, id) > (?2, ?3))
                 ORDER BY created_at, id LIMIT ?4"
            ),
            params![
                actor.map(|actor| actor.to_string()),
                created_at.map(Timestamp::unix_millis),
                id.map(|id| id.to_string()),
                limit,
            ],
            token,
        )
    }

    fn admin_tokens(&self) -> Result<Vec<Token>, StoreError> {
        many(
            self.connection(),
            &format!(
                "{TOKENS}
                 WHERE actor_id IN (
                     SELECT actor_id FROM grants WHERE scope = ?1 AND level = ?2 AND NOT is_revoked
                 )"
            ),
            params![scope_name(Scope::Workspace), Level::Admin.stored_name()],
            token,
        )
    }

    fn label(&self, id: LabelId) -> Result<Option<Label>, StoreError> {
        one(
            self.connection(),
            &format!("{LABELS} WHERE id = ?1"),
            params![id.to_string()],
            label,
        )
    }

    fn labels(&self) -> Result<Vec<Label>, StoreError> {
        many(
            self.connection(),
            &format!("{LABELS} ORDER BY id"),
            [],
            label,
        )
    }

    fn project(&self, id: ProjectId) -> Result<Option<Project>, StoreError> {
        one(
            self.connection(),
            &format!("{PROJECTS} WHERE id = ?1"),
            params![id.to_string()],
            project,
        )
    }

    fn projects(&self) -> Result<Vec<Project>, StoreError> {
        many(
            self.connection(),
            &format!("{PROJECTS} ORDER BY id"),
            [],
            project,
        )
    }

    fn lane(&self, id: LaneId) -> Result<Option<Lane>, StoreError> {
        one(
            self.connection(),
            &format!("{LANES} WHERE id = ?1"),
            params![id.to_string()],
            lane,
        )
    }

    fn lane_by_key(&self, key: &LaneKey) -> Result<Option<Lane>, StoreError> {
        one(
            self.connection(),
            &format!("{LANES} WHERE key = ?1"),
            params![key.as_str()],
            lane,
        )
    }

    fn lanes(&self) -> Result<Vec<Lane>, StoreError> {
        many(
            self.connection(),
            &format!("{LANES} ORDER BY key"),
            [],
            lane,
        )
    }

    fn lane_statuses(&self, lane: LaneId) -> Result<Vec<Status>, StoreError> {
        many(
            self.connection(),
            &format!("{STATUSES} WHERE lane_id = ?1 ORDER BY position, id"),
            params![lane.to_string()],
            status,
        )
    }

    fn status(&self, id: StatusId) -> Result<Option<Status>, StoreError> {
        one(
            self.connection(),
            &format!("{STATUSES} WHERE id = ?1"),
            params![id.to_string()],
            status,
        )
    }

    fn open_tasks_with_status(&self, status: StatusId) -> Result<u32, StoreError> {
        open_task_count(self.connection(), "statuses.id", status.as_uuid())
    }

    fn open_tasks_in_lane(&self, lane: LaneId) -> Result<u32, StoreError> {
        open_task_count(self.connection(), "statuses.lane_id", lane.as_uuid())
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
        let (sql, values) = tasks::query(selection);

        many(
            self.connection(),
            &sql,
            params_from_iter(values),
            listed_task,
        )
    }

    fn waiting_tasks(&self, selection: &WaitSelection<'_>) -> Result<Vec<WaitingTask>, StoreError> {
        let (sql, values) = tasks::waiting_query(selection);

        many(self.connection(), &sql, params_from_iter(values), |row| {
            Ok(WaitingTask {
                task: listed_task(row)?,
                since: Timestamp::from_unix_millis(row.get("rank")?),
            })
        })
    }

    fn open_sub_tasks(&self, task: TaskId) -> Result<Vec<SavedTask>, StoreError> {
        let closed = tasks::closed_types();

        many(
            self.connection(),
            &format!(
                "WITH RECURSIVE below (id, depth) AS (
                    SELECT tasks.id, 1 FROM tasks JOIN statuses ON statuses.id = status_id
                    WHERE parent_id = ?1 AND type NOT IN {closed}
                    UNION ALL
                    SELECT tasks.id, depth + 1 FROM below
                    JOIN tasks ON parent_id = below.id
                    JOIN statuses ON statuses.id = status_id
                    WHERE type NOT IN {closed}
                 )
                 {TASKS} JOIN below ON below.id = tasks.id
                 ORDER BY depth, created_at, tasks.id"
            ),
            params![task.to_string()],
            self::task,
        )
    }

    fn open_sub_task_ids(&self, task: TaskId) -> Result<Vec<TaskId>, StoreError> {
        let closed = tasks::closed_types();

        many(
            self.connection(),
            &format!(
                "SELECT tasks.id FROM tasks JOIN statuses ON statuses.id = status_id
                 WHERE parent_id = ?1 AND type NOT IN {closed}
                 ORDER BY tasks.id"
            ),
            params![task.to_string()],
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

    fn tasks_assigned_to(&self, actor: ActorId) -> Result<Vec<Task>, StoreError> {
        many(
            self.connection(),
            &format!("{TASKS} WHERE assignee_id = ?1 ORDER BY created_at, tasks.id"),
            params![actor.to_string()],
            |row| Ok(task(row)?.task),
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

    fn comment(&self, id: CommentId) -> Result<Option<ListedComment>, StoreError> {
        one(
            self.connection(),
            &format!("{COMMENTS} WHERE comments.id = ?1"),
            params![id.to_string()],
            listed_comment,
        )
    }

    fn comments(&self, selection: &CommentSelection) -> Result<Vec<ListedComment>, StoreError> {
        let CommentSelection { task, after, limit } = selection;
        let (time, id) = after.map_or((i64::MIN, String::new()), |(time, id)| {
            (time.unix_millis(), id.to_string())
        });

        many(
            self.connection(),
            &format!(
                "{COMMENTS}
                 WHERE comments.task_id = ?1
                    AND (comments.created_at, comments.id) > (?2, ?3)
                 ORDER BY comments.created_at, comments.id LIMIT ?4"
            ),
            params![task.to_string(), time, id, limit],
            listed_comment,
        )
    }

    fn replies(&self, comment: CommentId) -> Result<Vec<ListedComment>, StoreError> {
        many(
            self.connection(),
            &format!(
                "{COMMENTS} WHERE comments.parent_id = ?1
                 ORDER BY comments.created_at, comments.id"
            ),
            params![comment.to_string()],
            listed_comment,
        )
    }

    fn questions(
        &self,
        selection: &QuestionSelection<'_>,
    ) -> Result<Vec<ListedComment>, StoreError> {
        let QuestionSelection {
            actor,
            readable_lanes,
            task,
            my_turn,
            session,
            after,
            limit,
        } = *selection;
        let (time, id) = after.map_or((i64::MIN, String::new()), |(time, id)| {
            (time.unix_millis(), id.to_string())
        });
        let closed = tasks::closed_types();
        // Written into the SQL, because `SQLite` uses a partial index only for a
        // state that it knows. It finds the questions of the actor first: with an
        // `OR` in the main query, `SQLite` starts from all tasks of the lanes.
        let open = QuestionState::Open.stored_name();

        many(
            self.connection(),
            &format!(
                "{COMMENTS}
                 JOIN statuses ON statuses.id = tasks.status_id
                 WHERE comments.id IN (
                        SELECT id FROM comments
                        WHERE question_state = '{open}' AND author_id = ?1
                        UNION ALL
                        SELECT id FROM comments
                        WHERE question_state = '{open}' AND asked_id = ?1
                    )
                    AND tasks.lane_id IN (SELECT value FROM json_each(?2))
                    AND statuses.type NOT IN {closed}
                    AND (?3 IS NULL OR comments.task_id = ?3)
                    AND (NOT ?4 OR ifnull(last.author_id, comments.author_id) <> ?1)
                    AND (?5 IS NULL
                        OR (comments.author_id = ?1 AND comments.asked_session = ?5))
                    AND (comments.created_at, comments.id) > (?6, ?7)
                 ORDER BY comments.created_at, comments.id LIMIT ?8"
            ),
            params![
                actor.to_string(),
                json_list(readable_lanes),
                task.map(|task| task.to_string()),
                my_turn,
                session.map(Name::as_str),
                time,
                id,
                limit,
            ],
            listed_comment,
        )
    }

    fn waiting_questions(
        &self,
        selection: &QuestionWaitSelection<'_>,
    ) -> Result<Vec<WaitingQuestion>, StoreError> {
        let QuestionWaitSelection {
            actor,
            lanes,
            session,
            limit,
        } = *selection;
        let closed = tasks::closed_types();
        let open = QuestionState::Open.stored_name();
        let found = many(
            self.connection(),
            // Two texts can have the same time. Then no text comes after the last
            // one of the actor, and the last reply decides.
            &format!(
                "WITH waiting AS (
                    SELECT questions.id, questions.created_at, questions.author_id,
                        last.created_at AS last_created_at,
                        (SELECT max(created_at) FROM comments AS own
                         WHERE own.parent_id = questions.id AND own.author_id = ?1)
                            AS own_created_at
                    FROM comments AS questions
                    JOIN tasks ON tasks.id = questions.task_id
                    JOIN statuses ON statuses.id = tasks.status_id
                    LEFT JOIN comments AS last ON last.id = questions.last_reply_id
                    WHERE questions.id IN (
                            SELECT id FROM comments
                            WHERE question_state = '{open}' AND author_id = ?1
                                AND (?3 IS NULL OR asked_session IS ?3)
                            UNION ALL
                            SELECT id FROM comments
                            WHERE question_state = '{open}' AND asked_id = ?1
                        )
                        AND tasks.lane_id IN (SELECT value FROM json_each(?2))
                        AND statuses.type NOT IN {closed}
                        AND ifnull(last.author_id, questions.author_id) <> ?1
                 )
                 SELECT id, CASE
                        WHEN author_id <> ?1 AND own_created_at IS NULL THEN created_at
                        ELSE ifnull(
                            (SELECT min(replies.created_at) FROM comments AS replies
                             WHERE replies.parent_id = waiting.id AND replies.author_id <> ?1
                                AND replies.created_at
                                    > ifnull(own_created_at, waiting.created_at)),
                            last_created_at)
                    END AS since
                 FROM waiting
                 ORDER BY since, created_at, id LIMIT ?4"
            ),
            params![
                actor.to_string(),
                json_list(lanes),
                session.map(Name::as_str),
                limit,
            ],
            |row| {
                Ok((
                    CommentId::new(uuid(row, "id")?),
                    Timestamp::from_unix_millis(row.get("since")?),
                ))
            },
        )?;

        found
            .into_iter()
            .map(|(id, since)| {
                let question = self
                    .comment(id)?
                    .ok_or_else(|| StoreError::Damaged(format!("the question {id} is missing")))?;

                Ok(WaitingQuestion { question, since })
            })
            .collect()
    }

    fn waiting_mentions(
        &self,
        selection: &MentionSelection<'_>,
    ) -> Result<Vec<WaitingMention>, StoreError> {
        let MentionSelection {
            actor,
            lanes,
            limit,
        } = *selection;
        let found = many(
            self.connection(),
            &waiting_mentions_sql(),
            params![actor.to_string(), json_list(lanes), limit],
            |row| {
                Ok((
                    CommentId::new(uuid(row, "subject_id")?),
                    Timestamp::from_unix_millis(row.get("occurred_at")?),
                ))
            },
        )?;

        found
            .into_iter()
            .map(|(id, since)| {
                let comment = self
                    .comment(id)?
                    .ok_or_else(|| StoreError::Damaged(format!("the comment {id} is missing")))?;

                Ok(WaitingMention { comment, since })
            })
            .collect()
    }

    fn open_questions(&self, task: TaskId) -> Result<Vec<ListedComment>, StoreError> {
        let open = QuestionState::Open.stored_name();

        many(
            self.connection(),
            &format!(
                "{COMMENTS} WHERE comments.task_id = ?1 AND comments.question_state = '{open}'
                 ORDER BY comments.created_at, comments.id"
            ),
            params![task.to_string()],
            listed_comment,
        )
    }

    fn comment_count(&self, task: TaskId) -> Result<u32, StoreError> {
        Ok(self
            .connection()
            .prepare_cached("SELECT count(*) FROM comments WHERE task_id = ?1")?
            .query_row(params![task.to_string()], |row| row.get(0))?)
    }

    fn artifact(&self, id: ArtifactId) -> Result<Option<ListedArtifact>, StoreError> {
        one(
            self.connection(),
            &format!("{ARTIFACTS} WHERE artifacts.id = ?1"),
            params![id.to_string()],
            listed_artifact,
        )
    }

    fn artifacts(&self, selection: &ArtifactSelection) -> Result<Vec<ListedArtifact>, StoreError> {
        let ArtifactSelection {
            parent,
            with_archived,
            after,
            limit,
        } = selection;
        let (column, parent) = match parent {
            ArtifactParent::Task(task) => ("task_id", task.to_string()),
            ArtifactParent::Comment { comment, .. } => ("comment_id", comment.to_string()),
            ArtifactParent::Project(project) => ("project_id", project.to_string()),
        };
        let (time, id) = after.map_or((i64::MIN, String::new()), |(time, id)| {
            (time.unix_millis(), id.to_string())
        });

        many(
            self.connection(),
            &format!(
                "{ARTIFACTS}
                 WHERE artifacts.{column} = ?1 AND (?2 OR NOT artifacts.is_archived)
                    AND (artifacts.created_at, artifacts.id) > (?3, ?4)
                 ORDER BY artifacts.created_at, artifacts.id LIMIT ?5"
            ),
            params![parent, with_archived, time, id, limit],
            listed_artifact,
        )
    }

    fn artifact_count(&self, task: TaskId) -> Result<u32, StoreError> {
        Ok(self
            .connection()
            .prepare_cached(
                "SELECT count(*) FROM artifacts WHERE task_id = ?1 AND NOT is_archived",
            )?
            .query_row(params![task.to_string()], |row| row.get(0))?)
    }

    fn uses_file(&self, file: FileHash) -> Result<bool, StoreError> {
        Ok(self
            .connection()
            .prepare_cached("SELECT EXISTS (SELECT 1 FROM artifacts WHERE content_hash = ?1)")?
            .query_row(params![file.to_string()], |row| row.get(0))?)
    }

    fn search(&self, selection: &SearchSelection<'_>) -> Result<Vec<SearchResult>, StoreError> {
        // The index has no form for a search without a word.
        let Some(words) = search::Words::of(selection.text) else {
            return Ok(Vec::new());
        };

        many(
            self.connection(),
            search::QUERY,
            params![
                words.anywhere,
                words.in_title,
                json_list(selection.readable_lanes),
                json_list(selection.readable_projects),
                selection.after.map(|place| place.is_in_title),
                selection.after.map(|place| place.id.to_string()),
                selection.limit,
            ],
            search_result,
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

/// Counts the open tasks whose status has this value in a column.
fn open_task_count(connection: &Connection, column: &str, id: Uuid) -> Result<u32, StoreError> {
    let closed = tasks::closed_types();
    let count = one(
        connection,
        &format!(
            "SELECT count(*) AS count FROM statuses JOIN tasks ON status_id = statuses.id
             WHERE {column} = ?1 AND type NOT IN {closed}"
        ),
        params![id.to_string()],
        |row| Ok(row.get("count")?),
    )?;

    Ok(count.unwrap_or_default())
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

fn grant(row: &Row<'_>) -> Result<Grant, StoreError> {
    let lane = optional_uuid(row, "lane_id")?.map(LaneId::new);
    let project = optional_uuid(row, "project_id")?.map(ProjectId::new);

    Ok(Grant::from_stored(StoredGrant {
        id: GrantId::new(uuid(row, "id")?),
        actor: ActorId::new(uuid(row, "actor_id")?),
        level: named(row, "level")?,
        scope: checked(row, "scope", |name| stored_scope(&name, lane, project))?,
        is_revoked: row.get("is_revoked")?,
    }))
}

fn listed_grant(row: &Row<'_>) -> Result<ListedGrant, StoreError> {
    let lane_key: Option<String> = row.get("lane_key")?;

    Ok(ListedGrant {
        grant: grant(row)?,
        actor: checked(row, "handle", |handle| Handle::new(handle).ok())?,
        lane: lane_key
            .map(|key| LaneKey::new(key).map_err(|_| damaged("lane_key")))
            .transpose()?,
        project: optional_text(row, "project_name")?,
    })
}

fn label(row: &Row<'_>) -> Result<Label, StoreError> {
    Ok(Label::from_stored(StoredLabel {
        id: LabelId::new(uuid(row, "id")?),
        scope: optional_uuid(row, "lane_id")?
            .map_or(Scope::Workspace, |lane| Scope::Lane(LaneId::new(lane))),
        name: checked(row, "name", |name| Name::new(name).ok())?,
        color: color(row)?,
        description: optional_text(row, "description")?,
        is_archived: row.get("is_archived")?,
    }))
}

fn project(row: &Row<'_>) -> Result<Project, StoreError> {
    let description: Option<String> = row.get("description")?;
    let target_at: Option<i64> = row.get("target_at")?;

    Ok(Project::from_stored(StoredProject {
        id: ProjectId::new(uuid(row, "id")?),
        name: checked(row, "name", |name| Name::new(name).ok())?,
        description: description
            .map(|text| LongText::new(text).map_err(|_| damaged("description")))
            .transpose()?,
        status: named(row, "status")?,
        target_at: target_at.map(Timestamp::from_unix_millis),
        is_archived: row.get("is_archived")?,
    }))
}

fn color(row: &Row<'_>) -> Result<Option<Color>, StoreError> {
    let color: Option<String> = row.get("color")?;

    color
        .map(|text| Color::new(text).map_err(|_| damaged("color")))
        .transpose()
}

fn status(row: &Row<'_>) -> Result<Status, StoreError> {
    Ok(Status::from_stored(StoredStatus {
        id: StatusId::new(uuid(row, "id")?),
        lane: LaneId::new(uuid(row, "lane_id")?),
        name: checked(row, "name", |name| Name::new(name).ok())?,
        status_type: named(row, "type")?,
        position: row.get("position")?,
        color: color(row)?,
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
        is_archived: row.get("is_archived")?,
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
                .map(|text| {
                    Ok::<_, StoreError>(Description {
                        text: LongText::new(text).map_err(|_| damaged("description"))?,
                        origin: named(row, "description_origin")?,
                    })
                })
                .transpose()?,
            lane: LaneId::new(uuid(row, "lane_id")?),
            status: StatusId::new(uuid(row, "status_id")?),
            status_type: named(row, "status_type")?,
            parent: optional_uuid(row, "parent_id")?.map(TaskId::new),
            project: optional_uuid(row, "project_id")?.map(ProjectId::new),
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
        obstacles: Obstacles::from_stored(row.get("is_blocked")?, row.get("has_open_sub_tasks")?),
        lane: LaneId::new(uuid(row, "lane_id")?),
        status: StatusId::new(uuid(row, "status_id")?),
        status_name: checked(row, "status_name", |name| Name::new(name).ok())?,
        status_type: named(row, "status_type")?,
        project: optional_uuid(row, "project_id")?
            .map(ProjectId::new)
            .zip(optional_text(row, "project_name")?),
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

fn listed_comment(row: &Row<'_>) -> Result<ListedComment, StoreError> {
    let lane_key = checked(row, "lane_key", |key| LaneKey::new(key).ok())?;
    let edited_at: Option<i64> = row.get("edited_at")?;

    Ok(ListedComment {
        comment: Comment::from_stored(StoredComment {
            id: CommentId::new(uuid(row, "id")?),
            task: TaskId::new(uuid(row, "task_id")?),
            parent: optional_uuid(row, "parent_id")?.map(CommentId::new),
            body: checked(row, "body", |text| LongText::new(text).ok())?,
            author: ActorId::new(uuid(row, "author_id")?),
            origin: named(row, "origin")?,
            created_at: Timestamp::from_unix_millis(row.get("created_at")?),
            edited_at: edited_at.map(Timestamp::from_unix_millis),
            question: question(row)?,
        }),
        author: checked(row, "author", |handle| Handle::new(handle).ok())?,
        task: TaskKey::new(lane_key, task_number(row, "number")?),
        asked: optional_handle(row, "asked")?,
        last_replier: optional_handle(row, "last_replier")?,
    })
}

fn question(row: &Row<'_>) -> Result<Option<Question>, StoreError> {
    let Some(asked) = optional_uuid(row, "asked_id")? else {
        return Ok(None);
    };
    let last_reply = match optional_uuid(row, "last_id")? {
        Some(id) => Some(LastReply {
            id: CommentId::new(id),
            author: ActorId::new(uuid(row, "last_author_id")?),
            created_at: Timestamp::from_unix_millis(row.get("last_created_at")?),
        }),
        None => None,
    };

    Ok(Some(Question {
        asked: ActorId::new(asked),
        session: optional_text(row, "asked_session")?,
        state: named(row, "question_state")?,
        last_reply,
        answer: optional_uuid(row, "answer_id")?.map(CommentId::new),
    }))
}

fn optional_handle(row: &Row<'_>, column: &'static str) -> Result<Option<Handle>, StoreError> {
    let handle: Option<String> = row.get(column)?;

    handle
        .map(|handle| Handle::new(handle).map_err(|_| damaged(column)))
        .transpose()
}

fn listed_artifact(row: &Row<'_>) -> Result<ListedArtifact, StoreError> {
    let task = optional_uuid(row, "task_id")?.map(TaskId::new);
    let comment = optional_uuid(row, "comment_id")?.map(CommentId::new);
    let project = optional_uuid(row, "project_id")?.map(ProjectId::new);
    let parent =
        stored_artifact_parent(task, comment, project).ok_or_else(|| damaged("task_id"))?;
    let work = match parent {
        ArtifactParent::Task(id) | ArtifactParent::Comment { task: id, .. } => {
            let lane_key = checked(row, "lane_key", |key| LaneKey::new(key).ok())?;

            ArtifactWork::Task {
                id,
                key: TaskKey::new(lane_key, task_number(row, "number")?),
                lane: LaneId::new(uuid(row, "lane_id")?),
            }
        }
        ArtifactParent::Project(id) => ArtifactWork::Project {
            id,
            name: checked(row, "project_name", |name| Name::new(name).ok())?,
        },
    };
    let content = StoredContent {
        uri: row.get("uri")?,
        file_name: row.get("file_name")?,
        media_type: row.get("media_type")?,
        size: row.get("size")?,
        content_hash: row.get("content_hash")?,
    };

    Ok(ListedArtifact {
        artifact: Artifact::from_stored(StoredArtifact {
            id: ArtifactId::new(uuid(row, "id")?),
            parent,
            title: checked(row, "title", |title| Title::new(title).ok())?,
            content: content.read().ok_or_else(|| damaged("content_hash"))?,
            usage: named(row, "usage")?,
            kind: optional_text(row, "kind")?,
            origin: named(row, "origin")?,
            replaces: optional_uuid(row, "replaces_id")?.map(ArtifactId::new),
            created_by: ActorId::new(uuid(row, "created_by")?),
            created_at: Timestamp::from_unix_millis(row.get("created_at")?),
            is_archived: row.get("is_archived")?,
        }),
        creator: checked(row, "handle", |handle| Handle::new(handle).ok())?,
        work,
    })
}

fn search_result(row: &Row<'_>) -> Result<SearchResult, StoreError> {
    let id = uuid(row, "object_id")?;
    let object: String = row.get("object")?;

    Ok(SearchResult {
        object: match object.as_str() {
            "task" => SearchedId::Task(TaskId::new(id)),
            "comment" => SearchedId::Comment(CommentId::new(id)),
            "project" => SearchedId::Project(ProjectId::new(id)),
            "artifact" => SearchedId::Artifact(ArtifactId::new(id)),
            _ => return Err(damaged("object")),
        },
        place: SearchPlace {
            is_in_title: row.get("is_in_title")?,
            id,
        },
        excerpt: row.get("excerpt")?,
    })
}

fn token(row: &Row<'_>) -> Result<Token, StoreError> {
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
    Priority::from_rank(row.get("priority")?).ok_or_else(|| damaged("priority"))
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

/// Selects the newest mention of the actor `?1` on each task in the lanes `?2`, if
/// the actor did nothing on the task since. `?3` is the maximum number.
fn waiting_mentions_sql() -> String {
    let mentioned = EventType::CommentMentioned.name();
    let relation_events = [EventType::RelationAdded, EventType::RelationRemoved]
        .map(|event| format!("'{}'", event.name()))
        .join(", ");
    let relation_type = events::relation_value(relation::TYPE);
    let of_text = RelationType::Mentions.stored_name();
    // A text on a different task can make a relation of the type `mentions`.
    //
    // Without the `+`, `SQLite` converts the expression to the type of the
    // column. Then it cannot use the index, and reads all later events for each
    // mention.
    let [no_event_as_source, no_event_as_target] =
        [relation::SOURCE, relation::TARGET].map(|side| {
            let task = events::relation_value(side);

            format!(
                "NOT EXISTS (
                    SELECT 1 FROM events
                    WHERE events.type IN ({relation_events})
                        AND {task} = +mentions.task_id
                        AND events.number > mentions.number AND events.actor_id = ?1
                        AND {relation_type} <> '{of_text}'
                )"
            )
        });

    // With `max`, `SQLite` takes the other columns from the same row. An
    // artifact of a comment also has the task.
    format!(
        "WITH mentions AS (
            SELECT max(events.number) AS number, events.subject_id, events.occurred_at,
                comments.task_id
            FROM events
            JOIN comments ON comments.id = events.subject_id
            JOIN tasks ON tasks.id = comments.task_id
            WHERE events.type = '{mentioned}'
                AND events.changes ->> '{MENTIONED_ACTOR}' = ?1
                AND events.actor_id <> ?1
                AND tasks.lane_id IN (SELECT value FROM json_each(?2))
            GROUP BY comments.task_id
         )
         SELECT subject_id, occurred_at FROM mentions
         WHERE NOT EXISTS (
                SELECT 1 FROM (
                    SELECT mentions.task_id AS id
                    UNION ALL
                    SELECT id FROM comments WHERE task_id = mentions.task_id
                    UNION ALL
                    SELECT id FROM artifacts WHERE task_id = mentions.task_id
                ) AS objects
                JOIN events ON events.subject_id = objects.id
                WHERE events.number > mentions.number AND events.actor_id = ?1
            )
            AND {no_event_as_source}
            AND {no_event_as_target}
         ORDER BY number DESC LIMIT ?3"
    )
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

#[cfg(test)]
mod tests {
    use trasker_domain::HistoryId;

    use super::{super::schema, *};

    /// Without an index, the query reads all later events for each mention. That is
    /// correct but too slow, so no other fast test shows it.
    #[test]
    fn the_waiting_mentions_read_the_events_only_with_an_index() {
        let mut connection = Connection::open_in_memory().unwrap();

        schema::create(&mut connection, HistoryId::new(Uuid::now_v7())).unwrap();

        let plan = many(
            &connection,
            &format!("EXPLAIN QUERY PLAN {}", waiting_mentions_sql()),
            params!["", "[]", 20],
            |row| Ok(row.get::<_, String>("detail")?),
        )
        .unwrap();
        let mut reads_of_events: Vec<_> = plan
            .iter()
            .filter(|step| step.split(' ').nth(1) == Some("events"))
            .map(String::as_str)
            .collect();

        reads_of_events.sort_unstable();

        assert_eq!(
            reads_of_events,
            [
                "SEARCH events USING INDEX events_by_mentioned_actor (<expr>=?)",
                "SEARCH events USING INDEX events_by_subject (subject_id=? AND number>?)",
                "SEARCH events USING INDEX relation_events_by_source (<expr>=? AND number>?)",
                "SEARCH events USING INDEX relation_events_by_target (<expr>=? AND number>?)",
            ],
            "{plan:#?}"
        );
    }
}
