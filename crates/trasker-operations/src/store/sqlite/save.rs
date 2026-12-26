#![warn(clippy::wildcard_enum_match_arm)]

use rusqlite::{Connection, params};
use trasker_domain::{
    LongText, ShortText, Timestamp,
    access::{Actor, Grant, Token, Workspace},
    events::SavedRequest,
    flow::{Lane, Status},
    work::{Label, Task},
};

use crate::{
    access::SecretHash,
    events::format,
    store::{Change, Changes, NewEvent, StoreError},
    stored_name::{StoredName, priority_number, scope_name},
};

/// Writes the objects first and the events last, into the open transaction.
pub(super) fn all(connection: &Connection, command: &Changes) -> Result<(), StoreError> {
    for change in &command.objects {
        match change {
            Change::Workspace(changed) => workspace(connection, changed.object())?,
            Change::Actor(changed) => actor(connection, changed.object())?,
            Change::Grant(changed) => grant(connection, changed.object())?,
            Change::Token(changed, hash) => token(connection, changed.object(), hash)?,
            Change::Label(changed) => label(connection, changed.object())?,
            Change::Lane(changed) => lane(connection, changed.object())?,
            Change::Status(changed) => status(connection, changed.object())?,
            Change::Task(changed) => task(connection, changed.object())?,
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

fn workspace(connection: &Connection, workspace: &Workspace) -> Result<(), StoreError> {
    connection
        .prepare_cached("INSERT INTO workspace (id, name) VALUES (?1, ?2)")?
        .execute(params![
            workspace.id().to_string(),
            workspace.name().as_str()
        ])?;

    Ok(())
}

fn actor(connection: &Connection, actor: &Actor) -> Result<(), StoreError> {
    connection
        .prepare_cached(
            "INSERT INTO actors (id, handle, display_name, kind, origin, state)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?
        .execute(params![
            actor.id().to_string(),
            actor.handle().as_str(),
            actor.display_name().as_str(),
            actor.kind().stored_name(),
            actor.origin().stored_name(),
            actor.state().stored_name(),
        ])?;

    Ok(())
}

fn grant(connection: &Connection, grant: &Grant) -> Result<(), StoreError> {
    connection
        .prepare_cached(
            "INSERT INTO grants (id, actor_id, level, scope, lane_id)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?
        .execute(params![
            grant.id().to_string(),
            grant.actor().to_string(),
            grant.level().stored_name(),
            scope_name(grant.scope()),
            grant.scope().lane().map(|lane| lane.to_string()),
        ])?;

    Ok(())
}

fn token(connection: &Connection, token: &Token, hash: &SecretHash) -> Result<(), StoreError> {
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

fn label(connection: &Connection, label: &Label) -> Result<(), StoreError> {
    connection
        .prepare_cached("INSERT INTO labels (id, name, description) VALUES (?1, ?2, ?3)")?
        .execute(params![
            label.id().to_string(),
            label.name().as_str(),
            label.description().map(ShortText::as_str),
        ])?;

    Ok(())
}

fn lane(connection: &Connection, lane: &Lane) -> Result<(), StoreError> {
    connection
        .prepare_cached(
            "INSERT INTO lanes (id, key, name, description, default_status_id)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?
        .execute(params![
            lane.id().to_string(),
            lane.key().as_str(),
            lane.name().as_str(),
            lane.description().map(ShortText::as_str),
            lane.default_status().to_string(),
        ])?;

    Ok(())
}

fn status(connection: &Connection, status: &Status) -> Result<(), StoreError> {
    connection
        .prepare_cached(
            "INSERT INTO statuses (id, lane_id, name, type, position)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )?
        .execute(params![
            status.id().to_string(),
            status.lane().to_string(),
            status.name().as_str(),
            status.status_type().stored_name(),
            status.position(),
        ])?;

    Ok(())
}

fn task(connection: &Connection, task: &Task) -> Result<(), StoreError> {
    let number = task.key().number().get();

    // The version 0 is not a number of an event. Without a new version from an
    // event, the commit fails.
    connection
        .prepare_cached(
            "INSERT INTO tasks
             (id, lane_id, number, title, description, status_id, priority, due_at,
              created_by, created_at, updated_at, version)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0)",
        )?
        .execute(params![
            task.id().to_string(),
            task.lane().to_string(),
            number,
            task.title().as_str(),
            task.description().map(LongText::as_str),
            task.status().to_string(),
            priority_number(task.priority()),
            task.due_at().map(Timestamp::unix_millis),
            task.created_by().to_string(),
            task.created_at().unix_millis(),
            task.updated_at().unix_millis(),
        ])?;
    connection
        .prepare_cached(
            "UPDATE lanes SET next_task_number = max(next_task_number, ?2 + 1) WHERE id = ?1",
        )?
        .execute(params![task.lane().to_string(), number])?;

    Ok(())
}

fn event(
    connection: &Connection,
    command: &Changes,
    new_event: &NewEvent,
) -> Result<(), StoreError> {
    let cause = &command.cause;
    let (token, token_kind) = cause.token.unzip();
    let lanes: Vec<String> = new_event
        .data
        .lanes()
        .iter()
        .map(ToString::to_string)
        .collect();
    let failed = |error: Box<dyn std::error::Error + Send + Sync>| StoreError::Failed(error);
    let stored = format::encode(&new_event.data).map_err(|error| failed(error.into()))?;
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
