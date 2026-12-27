#![warn(clippy::wildcard_enum_match_arm)]

use std::fmt::Display;

use rusqlite::{Connection, params};
use trasker_domain::{
    Changed, Color, LongText, Name, ShortText, Timestamp,
    access::{Actor, Grant, Token, Workspace},
    collaboration::{Artifact, Comment},
    events::SavedRequest,
    flow::{Lane, Status},
    planning::Project,
    work::{Label, Relation, Task},
};

use super::load::json_list;
use crate::{
    access::SecretHash,
    events::format,
    metadata::value_to_json,
    store::{Change, Changes, NewEvent, StoreError},
    stored_name::{StoredContent, StoredName, scope_name},
};

/// Writes the objects first and the events last, into the open transaction.
pub(super) fn all(connection: &Connection, command: &Changes) -> Result<(), StoreError> {
    for change in &command.objects {
        match change {
            Change::Workspace(changed) => workspace(connection, changed)?,
            Change::Actor(changed) => actor(connection, changed)?,
            Change::Grant(changed) => grant(connection, changed)?,
            Change::NewToken(changed, hash) => new_token(connection, changed.object(), hash)?,
            Change::RevokedToken(changed) => revoked_token(connection, changed.object())?,
            Change::Label(changed) => label(connection, changed)?,
            Change::Lane(changed) => lane(connection, changed)?,
            Change::Status(changed) => status(connection, changed)?,
            Change::Project(changed) => project(connection, changed)?,
            Change::Task(changed) => task(connection, changed)?,
            Change::Relation(changed) => relation(connection, changed)?,
            Change::Comment(changed) => comment(connection, changed)?,
            Change::Artifact(changed) => artifact(connection, changed)?,
        }
    }

    for new_event in &command.events {
        event(connection, command, new_event)?;
    }

    forget_old_requests(connection, command.occurred_at)?;

    if let Some(saved) = &command.request {
        request(connection, saved)?;
    }

    Ok(())
}

fn forget_old_requests(connection: &Connection, now: Timestamp) -> Result<(), StoreError> {
    connection
        .prepare_cached("DELETE FROM requests WHERE saved_at <= ?1")?
        .execute(params![SavedRequest::forget_until(now).unix_millis()])?;

    Ok(())
}

fn request(connection: &Connection, request: &SavedRequest) -> Result<(), StoreError> {
    connection
        .prepare_cached(
            "INSERT INTO requests (actor_id, request_id, content_hash, result_id, saved_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?
        .execute(params![
            request.actor.to_string(),
            request.sent.id.as_str(),
            request.sent.content.as_bytes(),
            request.result.to_string(),
            request.saved_at.unix_millis(),
        ])?;

    Ok(())
}

fn workspace(connection: &Connection, changed: &Changed<Workspace>) -> Result<(), StoreError> {
    let workspace = changed.object();
    let sql = if changed.is_new() {
        "INSERT INTO workspace (id, name) VALUES (?1, ?2)"
    } else {
        "UPDATE workspace SET name = ?2 WHERE id = ?1"
    };

    let saved = connection.prepare_cached(sql)?.execute(params![
        workspace.id().to_string(),
        workspace.name().as_str(),
    ])?;

    check_saved(saved, "workspace", workspace.id())
}

const NEW_ACTOR: &str = "INSERT INTO actors (id, handle, display_name, kind, origin, state)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6)";

/// It has the same values as `NEW_ACTOR`.
const EXISTING_ACTOR: &str = "UPDATE actors SET
     handle = ?2, display_name = ?3, kind = ?4, origin = ?5, state = ?6
     WHERE id = ?1";

fn actor(connection: &Connection, changed: &Changed<Actor>) -> Result<(), StoreError> {
    let actor = changed.object();
    let sql = if changed.is_new() {
        NEW_ACTOR
    } else {
        EXISTING_ACTOR
    };

    let saved = connection.prepare_cached(sql)?.execute(params![
        actor.id().to_string(),
        actor.handle().as_str(),
        actor.display_name().as_str(),
        actor.kind().stored_name(),
        actor.origin().stored_name(),
        actor.state().stored_name(),
    ])?;

    check_saved(saved, "actor", actor.id())
}

const NEW_GRANT: &str = "INSERT INTO grants
     (id, actor_id, level, scope, lane_id, project_id, is_revoked)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";

/// It has the same values as `NEW_GRANT`.
const EXISTING_GRANT: &str = "UPDATE grants SET
     actor_id = ?2, level = ?3, scope = ?4, lane_id = ?5, project_id = ?6,
     is_revoked = ?7
     WHERE id = ?1";

fn grant(connection: &Connection, changed: &Changed<Grant>) -> Result<(), StoreError> {
    let grant = changed.object();
    let sql = if changed.is_new() {
        NEW_GRANT
    } else {
        EXISTING_GRANT
    };

    let saved = connection.prepare_cached(sql)?.execute(params![
        grant.id().to_string(),
        grant.actor().to_string(),
        grant.level().stored_name(),
        scope_name(grant.scope()),
        grant.scope().lane().map(|lane| lane.to_string()),
        grant.scope().project().map(|project| project.to_string()),
        grant.is_revoked(),
    ])?;

    check_saved(saved, "grant", grant.id())
}

fn new_token(connection: &Connection, token: &Token, hash: &SecretHash) -> Result<(), StoreError> {
    connection
        .prepare_cached(
            "INSERT INTO tokens
             (id, name, actor_id, kind, secret_hash, created_at, expires_at, revoked_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?
        .execute(params![
            token.id().to_string(),
            token.name().as_str(),
            token.actor().to_string(),
            token.kind().stored_name(),
            hash.as_bytes(),
            token.created_at().unix_millis(),
            token.expires_at().map(Timestamp::unix_millis),
            token.revoked_at().map(Timestamp::unix_millis),
        ])?;

    Ok(())
}

fn revoked_token(connection: &Connection, token: &Token) -> Result<(), StoreError> {
    let saved = connection
        .prepare_cached("UPDATE tokens SET revoked_at = ?2 WHERE id = ?1")?
        .execute(params![
            token.id().to_string(),
            token.revoked_at().map(Timestamp::unix_millis),
        ])?;

    check_saved(saved, "token", token.id())
}

const NEW_LABEL: &str = "INSERT INTO labels
     (id, lane_id, name, color, description, is_archived)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6)";

/// It has the same values as `NEW_LABEL`.
const EXISTING_LABEL: &str = "UPDATE labels SET
     lane_id = ?2, name = ?3, color = ?4, description = ?5, is_archived = ?6
     WHERE id = ?1";

fn label(connection: &Connection, changed: &Changed<Label>) -> Result<(), StoreError> {
    let label = changed.object();
    let sql = if changed.is_new() {
        NEW_LABEL
    } else {
        EXISTING_LABEL
    };

    let saved = connection.prepare_cached(sql)?.execute(params![
        label.id().to_string(),
        label.scope().lane().map(|lane| lane.to_string()),
        label.name().as_str(),
        label.color().map(Color::as_str),
        label.description().map(ShortText::as_str),
        label.is_archived(),
    ])?;

    check_saved(saved, "label", label.id())
}

/// An update of a missing row changes nothing, and gives no error.
fn check_saved(rows: usize, object: &str, id: impl Display) -> Result<(), StoreError> {
    if rows != 1 {
        return Err(StoreError::Damaged(format!("the {object} {id} is missing")));
    }

    Ok(())
}

const NEW_LANE: &str = "INSERT INTO lanes
     (id, key, name, description, default_status_id, is_archived)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6)";

/// It has the same values as `NEW_LANE`.
const EXISTING_LANE: &str = "UPDATE lanes SET
     key = ?2, name = ?3, description = ?4, default_status_id = ?5, is_archived = ?6
     WHERE id = ?1";

fn lane(connection: &Connection, changed: &Changed<Lane>) -> Result<(), StoreError> {
    let lane = changed.object();
    let sql = if changed.is_new() {
        NEW_LANE
    } else {
        EXISTING_LANE
    };

    let saved = connection.prepare_cached(sql)?.execute(params![
        lane.id().to_string(),
        lane.key().as_str(),
        lane.name().as_str(),
        lane.description().map(ShortText::as_str),
        lane.default_status().to_string(),
        lane.is_archived(),
    ])?;

    check_saved(saved, "lane", lane.id())
}

const NEW_STATUS: &str = "INSERT INTO statuses
     (id, lane_id, name, type, position, color, description, is_archived)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)";

/// It has the same values as `NEW_STATUS`.
const EXISTING_STATUS: &str = "UPDATE statuses SET
     lane_id = ?2, name = ?3, type = ?4, position = ?5, color = ?6, description = ?7,
     is_archived = ?8
     WHERE id = ?1";

fn status(connection: &Connection, changed: &Changed<Status>) -> Result<(), StoreError> {
    let status = changed.object();
    let sql = if changed.is_new() {
        NEW_STATUS
    } else {
        EXISTING_STATUS
    };

    let saved = connection.prepare_cached(sql)?.execute(params![
        status.id().to_string(),
        status.lane().to_string(),
        status.name().as_str(),
        status.status_type().stored_name(),
        status.position(),
        status.color().map(Color::as_str),
        status.description().map(ShortText::as_str),
        status.is_archived(),
    ])?;

    check_saved(saved, "status", status.id())
}

const NEW_PROJECT: &str = "INSERT INTO projects
     (id, name, description, status, target_at, is_archived)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6)";

/// It has the same values as `NEW_PROJECT`.
const EXISTING_PROJECT: &str = "UPDATE projects SET
     name = ?2, description = ?3, status = ?4, target_at = ?5, is_archived = ?6
     WHERE id = ?1";

fn project(connection: &Connection, changed: &Changed<Project>) -> Result<(), StoreError> {
    let project = changed.object();
    let sql = if changed.is_new() {
        NEW_PROJECT
    } else {
        EXISTING_PROJECT
    };

    let saved = connection.prepare_cached(sql)?.execute(params![
        project.id().to_string(),
        project.name().as_str(),
        project.description().map(LongText::as_str),
        project.status().stored_name(),
        project.target_at().map(Timestamp::unix_millis),
        project.is_archived(),
    ])?;

    check_saved(saved, "project", project.id())
}

/// The version 0 is not a number of an event. If no event gives a new task its
/// version, the commit fails.
const NEW_TASK: &str = "INSERT INTO tasks
     (id, lane_id, number, title, description, status_id, priority, due_at,
      created_by, created_at, updated_at, assignee_id, assignee_session, taken_at,
      origin, external_ref, parent_id, description_origin, project_id, version)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
             ?18, ?19, 0)";

/// It has the same values as `NEW_TASK`, but it keeps the version. Only an event
/// changes that.
const EXISTING_TASK: &str = "UPDATE tasks SET
     lane_id = ?2, number = ?3, title = ?4, description = ?5, status_id = ?6, priority = ?7,
     due_at = ?8, created_by = ?9, created_at = ?10, updated_at = ?11,
     assignee_id = ?12, assignee_session = ?13, taken_at = ?14, origin = ?15, external_ref = ?16,
     parent_id = ?17, description_origin = ?18, project_id = ?19
     WHERE id = ?1";

fn task(connection: &Connection, changed: &Changed<Task>) -> Result<(), StoreError> {
    let task = changed.object();
    let number = task.key().number().get();

    if !changed.is_new() {
        old_key(connection, task)?;
    }

    let assignment = task.assignment();
    let hold = assignment.and_then(|assignment| assignment.hold.as_ref());
    let sql = if changed.is_new() {
        NEW_TASK
    } else {
        EXISTING_TASK
    };

    let saved = connection.prepare_cached(sql)?.execute(params![
        task.id().to_string(),
        task.lane().to_string(),
        number,
        task.title().as_str(),
        task.description()
            .map(|description| description.text.as_str()),
        task.status().to_string(),
        task.priority().rank(),
        task.due_at().map(Timestamp::unix_millis),
        task.created_by().to_string(),
        task.created_at().unix_millis(),
        task.updated_at().unix_millis(),
        assignment.map(|assignment| assignment.assignee.to_string()),
        hold.and_then(|hold| hold.session.as_ref().map(ShortText::as_str)),
        hold.map(|hold| hold.taken_at.unix_millis()),
        task.origin().stored_name(),
        task.external_ref().map(ShortText::as_str),
        task.parent().map(|parent| parent.to_string()),
        task.description()
            .map(|description| description.origin.stored_name()),
        task.project().map(|project| project.to_string()),
    ])?;

    check_saved(saved, "task", task.id())?;
    task_labels(connection, changed)?;

    connection
        .prepare_cached(
            "UPDATE lanes SET next_task_number = max(next_task_number, ?2 + 1) WHERE id = ?1",
        )?
        .execute(params![task.lane().to_string(), number])?;

    task_metadata(connection, task)
}

/// Keeps the key that the store has, if the task gets a different one.
fn old_key(connection: &Connection, task: &Task) -> Result<(), StoreError> {
    connection
        .prepare_cached(
            "INSERT INTO old_task_keys (lane_id, number, task_id)
             SELECT lane_id, number, id FROM tasks
             WHERE id = ?1 AND (lane_id, number) <> (?2, ?3)",
        )?
        .execute(params![
            task.id().to_string(),
            task.lane().to_string(),
            task.key().number().get(),
        ])?;

    Ok(())
}

fn task_metadata(connection: &Connection, task: &Task) -> Result<(), StoreError> {
    let id = task.id().to_string();
    let keys = json_list(task.metadata().iter().map(|(key, _)| key));

    connection
        .prepare_cached(
            "DELETE FROM task_metadata
             WHERE task_id = ?1 AND key NOT IN (SELECT value FROM json_each(?2))",
        )?
        .execute(params![id, keys])?;

    for (key, value) in task.metadata().iter() {
        connection
            .prepare_cached(
                "INSERT INTO task_metadata (task_id, key, value) VALUES (?1, ?2, ?3)
                 ON CONFLICT (task_id, key) DO UPDATE SET value = excluded.value
                 WHERE value <> excluded.value",
            )?
            .execute(params![id, key.as_str(), value_to_json(value).to_string()])?;
    }

    Ok(())
}

/// A relation never changes, so one that is not new is gone.
fn relation(connection: &Connection, changed: &Changed<Relation>) -> Result<(), StoreError> {
    let relation = changed.object();
    let id = relation.id().to_string();

    if !changed.is_new() {
        connection
            .prepare_cached("DELETE FROM relations WHERE id = ?1")?
            .execute(params![id])?;

        return Ok(());
    }

    connection
        .prepare_cached(
            "INSERT INTO relations (id, type, source_id, target_id, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?
        .execute(params![
            id,
            relation.relation_type().stored_name(),
            relation.source().to_string(),
            relation.target().to_string(),
            relation.created_at().unix_millis(),
        ])?;

    Ok(())
}

const NEW_COMMENT: &str = "INSERT INTO comments
     (id, task_id, parent_id, body, author_id, origin, created_at, edited_at, asked_id,
      asked_session, question_state, last_reply_id, answer_id)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)";

/// It has the same values as `NEW_COMMENT`.
const EXISTING_COMMENT: &str = "UPDATE comments SET
     task_id = ?2, parent_id = ?3, body = ?4, author_id = ?5, origin = ?6, created_at = ?7,
     edited_at = ?8, asked_id = ?9, asked_session = ?10, question_state = ?11, last_reply_id = ?12,
     answer_id = ?13
     WHERE id = ?1";

fn comment(connection: &Connection, changed: &Changed<Comment>) -> Result<(), StoreError> {
    let comment = changed.object();
    let question = comment.question();
    let session = question.and_then(|question| question.session.as_ref());
    let last_reply = question.and_then(|question| question.last_reply);
    let sql = if changed.is_new() {
        NEW_COMMENT
    } else {
        EXISTING_COMMENT
    };

    let saved = connection.prepare_cached(sql)?.execute(params![
        comment.id().to_string(),
        comment.task().to_string(),
        comment.parent().map(|parent| parent.to_string()),
        comment.body().as_str(),
        comment.author().to_string(),
        comment.origin().stored_name(),
        comment.created_at().unix_millis(),
        comment.edited_at().map(Timestamp::unix_millis),
        question.map(|question| question.asked.to_string()),
        session.map(Name::as_str),
        question.map(|question| question.state.stored_name()),
        last_reply.map(|reply| reply.id.to_string()),
        comment.answer().map(|answer| answer.to_string()),
    ])?;

    check_saved(saved, "comment", comment.id())
}

const NEW_ARTIFACT: &str = "INSERT INTO artifacts
     (id, task_id, comment_id, project_id, title, uri, usage, kind, origin, replaces_id,
      created_by, created_at, is_archived, file_name, media_type, size, content_hash)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)";

/// It has the same values as `NEW_ARTIFACT`.
const EXISTING_ARTIFACT: &str = "UPDATE artifacts SET
     task_id = ?2, comment_id = ?3, project_id = ?4, title = ?5, uri = ?6, usage = ?7, kind = ?8,
     origin = ?9, replaces_id = ?10, created_by = ?11, created_at = ?12, is_archived = ?13,
     file_name = ?14, media_type = ?15, size = ?16, content_hash = ?17
     WHERE id = ?1";

fn artifact(connection: &Connection, changed: &Changed<Artifact>) -> Result<(), StoreError> {
    let artifact = changed.object();
    let parent = artifact.parent();
    let content = StoredContent::new(artifact.content());
    let sql = if changed.is_new() {
        NEW_ARTIFACT
    } else {
        EXISTING_ARTIFACT
    };

    let saved = connection.prepare_cached(sql)?.execute(params![
        artifact.id().to_string(),
        parent.task().map(|task| task.to_string()),
        parent.comment().map(|comment| comment.to_string()),
        parent.project().map(|project| project.to_string()),
        artifact.title().as_str(),
        content.uri,
        artifact.usage().stored_name(),
        artifact.kind().map(ShortText::as_str),
        artifact.origin().stored_name(),
        artifact.replaces().map(|older| older.to_string()),
        artifact.created_by().to_string(),
        artifact.created_at().unix_millis(),
        artifact.is_archived(),
        content.file_name,
        content.media_type,
        content.size,
        content.content_hash,
    ])?;

    check_saved(saved, "artifact", artifact.id())
}

fn task_labels(connection: &Connection, changed: &Changed<Task>) -> Result<(), StoreError> {
    let task = changed.object();
    let id = task.id().to_string();
    let labels = json_list(task.labels());

    if !changed.is_new() {
        connection
            .prepare_cached(
                "DELETE FROM task_labels
                 WHERE task_id = ?1 AND label_id NOT IN (SELECT value FROM json_each(?2))",
            )?
            .execute(params![id, labels])?;
    }

    connection
        .prepare_cached(
            "INSERT INTO task_labels (task_id, label_id)
             SELECT ?1, value FROM json_each(?2) WHERE true
             ON CONFLICT DO NOTHING",
        )?
        .execute(params![id, labels])?;

    Ok(())
}

fn event(
    connection: &Connection,
    command: &Changes,
    new_event: &NewEvent,
) -> Result<(), StoreError> {
    let cause = command.cause_of(new_event);
    let (token, token_kind) = cause.token.unzip();
    let failed = |error: Box<dyn std::error::Error + Send + Sync>| StoreError::Failed(error);
    let stored = format::encode(&new_event.data).map_err(|error| failed(error.into()))?;
    let lanes: Vec<_> = stored.lanes.iter().map(ToString::to_string).collect();
    let lanes = serde_json::to_string(&lanes).map_err(|error| failed(error.into()))?;

    connection
        .prepare_cached(
            "INSERT INTO events
             (format_version, id, occurred_at, actor_id, session, token_id, token_kind,
              type, subject_id, lanes, changes, caused_by, request_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        )?
        .execute(params![
            format::FORMAT_VERSION,
            new_event.id.to_string(),
            command.occurred_at.unix_millis(),
            cause.actor.to_string(),
            cause.session.as_ref().map(ShortText::as_str),
            token.map(|id| id.to_string()),
            token_kind.map(StoredName::stored_name),
            stored.event_type,
            stored.subject.to_string(),
            lanes,
            stored.changes,
            cause.caused_by.map(|id| id.to_string()),
            cause.request_id.as_ref().map(ShortText::as_str),
        ])?;

    if let Some(task) = new_event.data.versioned_task() {
        connection
            .prepare_cached("UPDATE tasks SET version = ?2 WHERE id = ?1")?
            .execute(params![task.to_string(), connection.last_insert_rowid()])?;
    }

    Ok(())
}
