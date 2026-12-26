#![warn(clippy::wildcard_enum_match_arm)]

use super::EventType;
use crate::{
    ActorId, EventId, GrantId, LabelId, LaneId, Name, StatusId, TaskId, Timestamp, TokenId,
    WorkspaceId,
    access::{Actor, Grant, Token, TokenKind, Workspace},
    flow::{Lane, Status},
    work::{Label, Task},
};

/// The place of an event in the log. It always increases, and can have gaps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EventNumber(i64);

impl EventNumber {
    /// The place before the first event.
    pub const START: Self = Self(0);

    /// Makes a number that a store or a caller supplies.
    #[must_use]
    pub const fn new(number: i64) -> Self {
        Self(number)
    }

    /// The number without its type.
    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// A permanent record of one change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    /// The place in the log. The store sets it.
    pub number: EventNumber,
    /// The permanent identifier.
    pub id: EventId,
    /// When the change occurred.
    pub occurred_at: Timestamp,
    /// Who and what caused the change.
    pub cause: Cause,
    /// What changed.
    pub data: EventData,
}

/// Who and what caused a change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cause {
    /// The actor.
    pub actor: ActorId,
    /// The session that the caller gave.
    pub session: Option<Name>,
    /// The token of the command. Offline commands and calculated events have
    /// none.
    pub token: Option<(TokenId, TokenKind)>,
    /// The event that made the caller act.
    pub caused_by: Option<EventId>,
    /// The value that makes a repeat of the command safe.
    pub request_id: Option<Name>,
}

impl Cause {
    /// The cause of an offline command.
    #[must_use]
    pub fn system(actor: ActorId) -> Self {
        Self {
            actor,
            session: None,
            token: None,
            caused_by: None,
            request_id: None,
        }
    }
}

/// What changed, with the old and the new values. A new object has no old
/// values, so its event holds the object.
///
/// An event names other objects only by identifier.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "each name is the type of the event")]
pub enum EventData {
    WorkspaceInitialized(Workspace),
    ActorCreated(Actor),
    GrantGiven(Grant),
    TokenCreated(Token),
    LabelCreated(Label),
    LaneCreated(Lane),
    StatusCreated(Status),
    TaskCreated(Task),
}

/// The object that an event changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(missing_docs, reason = "each name is the type of the object")]
pub enum Subject {
    Workspace(WorkspaceId),
    Actor(ActorId),
    Grant(GrantId),
    Token(TokenId),
    Label(LabelId),
    Lane(LaneId),
    Status(StatusId),
    Task(TaskId),
}

impl EventData {
    /// The type of the event.
    #[must_use]
    pub fn event_type(&self) -> EventType {
        match self {
            Self::WorkspaceInitialized(_) => EventType::WorkspaceInitialized,
            Self::ActorCreated(_) => EventType::ActorCreated,
            Self::GrantGiven(_) => EventType::GrantGiven,
            Self::TokenCreated(_) => EventType::TokenCreated,
            Self::LabelCreated(_) => EventType::LabelCreated,
            Self::LaneCreated(_) => EventType::LaneCreated,
            Self::StatusCreated(_) => EventType::StatusCreated,
            Self::TaskCreated(_) => EventType::TaskCreated,
        }
    }

    /// The object that changed.
    #[must_use]
    pub fn subject(&self) -> Subject {
        match self {
            Self::WorkspaceInitialized(workspace) => Subject::Workspace(workspace.id()),
            Self::ActorCreated(actor) => Subject::Actor(actor.id()),
            Self::GrantGiven(grant) => Subject::Grant(grant.id()),
            Self::TokenCreated(token) => Subject::Token(token.id()),
            Self::LabelCreated(label) => Subject::Label(label.id()),
            Self::LaneCreated(lane) => Subject::Lane(lane.id()),
            Self::StatusCreated(status) => Subject::Status(status.id()),
            Self::TaskCreated(task) => Subject::Task(task.id()),
        }
    }

    /// The lanes that the change concerns. Filters use them. They do not
    /// control access.
    #[must_use]
    pub fn lanes(&self) -> Vec<LaneId> {
        match self {
            Self::LaneCreated(lane) => vec![lane.id()],
            Self::StatusCreated(status) => vec![status.lane()],
            Self::TaskCreated(task) => vec![task.lane()],
            Self::GrantGiven(grant) => grant.scope().lane().into_iter().collect(),
            Self::WorkspaceInitialized(_)
            | Self::ActorCreated(_)
            | Self::TokenCreated(_)
            | Self::LabelCreated(_) => Vec::new(),
        }
    }

    /// The task that gets a new version from this event (R3). A change to the
    /// holder or the metadata of a task gives none.
    #[must_use]
    pub fn versioned_task(&self) -> Option<TaskId> {
        match self {
            Self::TaskCreated(task) => Some(task.id()),
            Self::WorkspaceInitialized(_)
            | Self::ActorCreated(_)
            | Self::GrantGiven(_)
            | Self::TokenCreated(_)
            | Self::LabelCreated(_)
            | Self::LaneCreated(_)
            | Self::StatusCreated(_) => None,
        }
    }
}
