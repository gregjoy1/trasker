//! The format of the events of an actor.

use serde::{Deserialize, Serialize};
use trasker_domain::{
    ActorId, Name,
    access::{Actor, ActorState, Handle, StoredActor},
    events::{ActorUpdated, EventData, Replaced},
};

use crate::stored_name::StoredName;

use super::{FormatError, StoredData, Values, created_name, parse, read_name, replaced};

#[derive(Debug, Serialize, Deserialize)]
struct ActorChanges {
    handle: Values<String>,
    display_name: Values<String>,
    kind: Values<String>,
    origin: Values<String>,
    state: Values<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ActorNameChange {
    display_name: Values<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ActorStateChange {
    state: Values<String>,
}

pub(super) fn encode_created(actor: &Actor) -> serde_json::Result<String> {
    serde_json::to_string(&ActorChanges {
        handle: Values::created(actor.handle().to_string()),
        display_name: Values::created(actor.display_name().to_string()),
        kind: created_name(actor.kind()),
        origin: created_name(actor.origin()),
        state: created_name(actor.state()),
    })
}

pub(super) fn encode_updated(change: &ActorUpdated) -> serde_json::Result<String> {
    serde_json::to_string(&ActorNameChange {
        display_name: replaced(&change.display_name, ToString::to_string),
    })
}

pub(super) fn encode_state(change: Replaced<ActorState>) -> serde_json::Result<String> {
    serde_json::to_string(&ActorStateChange {
        state: replaced(&change, |state| state.stored_name().to_owned()),
    })
}

pub(super) fn decode_created(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: ActorChanges = parse(stored)?;

    Ok(EventData::ActorCreated(Actor::from_stored(StoredActor {
        id: ActorId::new(stored.subject),
        handle: changes
            .handle
            .read("handle", |handle| Handle::new(handle).ok())?,
        display_name: changes
            .display_name
            .read("display_name", |name| Name::new(name).ok())?,
        kind: read_name(changes.kind, "kind")?,
        origin: read_name(changes.origin, "origin")?,
        state: read_name(changes.state, "state")?,
    })))
}

pub(super) fn decode_updated(stored: &StoredData) -> Result<EventData, FormatError> {
    let changes: ActorNameChange = parse(stored)?;

    Ok(EventData::ActorUpdated(ActorUpdated {
        actor: ActorId::new(stored.subject),
        display_name: changes
            .display_name
            .read_both("display_name", |name| Name::new(name).ok())?,
    }))
}
