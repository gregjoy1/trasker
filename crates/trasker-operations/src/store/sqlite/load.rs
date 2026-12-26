use rusqlite::{Connection, OptionalExtension, Params, Row, params};
use trasker_domain::{
    ActorId, EventId, GrantId, HistoryId, LabelId, LaneId, Name, ShortText, StatusId, Timestamp,
    TokenId, WorkspaceId,
    access::{Actor, Grant, Handle, StoredActor, StoredToken, Token, Workspace, WorkspaceName},
    events::{Cause, Event, EventNumber},
    flow::{Lane, LaneKey, Status, StoredLane, StoredStatus},
    work::Label,
};
use uuid::Uuid;

use super::HasConnection;
use crate::{
    access::SecretHash,
    events::format::{self, StoredData},
    store::{Position, Reader, StoreError},
    stored_name::{StoredName, stored_scope},
};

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

    fn workspace_labels(&self) -> Result<Vec<Label>, StoreError> {
        many(
            self.connection(),
            "SELECT id, name, description FROM labels ORDER BY id",
            [],
            |row| {
                Ok(Label::from_stored(
                    LabelId::new(uuid(row, "id")?),
                    checked(row, "name", |name| Name::new(name).ok())?,
                    optional_text(row, "description")?,
                ))
            },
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

    fn events_after(&self, after: EventNumber, limit: u32) -> Result<Vec<Event>, StoreError> {
        many(
            self.connection(),
            "SELECT number, format_version, id, occurred_at, actor_id, session, token_id,
                    token_kind, type, subject_id, changes, caused_by, request_id
             FROM events WHERE number > ?1 ORDER BY number LIMIT ?2",
            params![after.get(), limit],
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

fn lane(row: &Row<'_>) -> Result<Lane, StoreError> {
    Ok(Lane::from_stored(StoredLane {
        id: LaneId::new(uuid(row, "id")?),
        key: checked(row, "key", |key| LaneKey::new(key).ok())?,
        name: checked(row, "name", |name| Name::new(name).ok())?,
        description: optional_text(row, "description")?,
        default_status: StatusId::new(uuid(row, "default_status_id")?),
    }))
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
