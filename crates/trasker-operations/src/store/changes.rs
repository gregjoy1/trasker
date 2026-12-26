#![warn(clippy::wildcard_enum_match_arm)]

use trasker_domain::{
    Changed, EventId, Timestamp,
    access::{Actor, Grant, Token, Workspace},
    events::{Cause, EventData, SavedRequest},
    flow::{Lane, NewLane, Status},
    work::{Label, Task},
};

use crate::{Identifiers, access::SecretHash};

/// Everything that one command saves. All its events have the same time and the
/// same cause.
#[derive(Debug)]
pub struct Changes {
    pub(super) cause: Cause,
    pub(super) occurred_at: Timestamp,
    pub(super) objects: Vec<Change>,
    pub(super) events: Vec<NewEvent>,
    pub(super) request: Option<SavedRequest>,
}

/// A changed object, together with its events.
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "each name is the type of the object")]
pub enum Change {
    Workspace(Changed<Workspace>),
    Actor(Changed<Actor>),
    Grant(Changed<Grant>),
    /// The hash is not a part of the token, so no event can contain it.
    Token(Changed<Token>, SecretHash),
    Label(Changed<Label>),
    Lane(Changed<Lane>),
    Status(Changed<Status>),
    Task(Changed<Task>),
}

/// An event that has no number yet.
#[derive(Clone, Debug)]
pub struct NewEvent {
    pub(super) id: EventId,
    pub(super) data: EventData,
}

impl Changes {
    /// Starts the changes of one command.
    #[must_use]
    pub fn new(cause: Cause, occurred_at: Timestamp) -> Self {
        Self {
            cause,
            occurred_at,
            objects: Vec::new(),
            events: Vec::new(),
            request: None,
        }
    }

    /// Adds a change after the others. The events get their numbers in this
    /// order. A change without an event changed nothing, so the store does not
    /// get it.
    pub fn add(&mut self, ids: &dyn Identifiers, change: Change) {
        if change.events().is_empty() {
            return;
        }

        self.events
            .extend(change.events().iter().map(|data| NewEvent {
                id: EventId::new(ids.next()),
                data: data.clone(),
            }));
        self.objects.push(change);
    }

    /// Says that the command changes no object.
    pub(crate) fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    /// Saves the `request_id` of the command, and names it in all its events.
    pub fn remember(&mut self, request: SavedRequest) {
        self.cause.request_id = Some(request.sent.id.clone());
        self.request = Some(request);
    }

    /// Adds a new lane together with its statuses.
    pub fn add_new_lane(&mut self, ids: &dyn Identifiers, new: NewLane) {
        self.add(ids, Change::Lane(new.lane));

        for status in new.statuses {
            self.add(ids, Change::Status(status));
        }
    }
}

impl Change {
    fn events(&self) -> &[EventData] {
        match self {
            Self::Workspace(changed) => changed.events(),
            Self::Actor(changed) => changed.events(),
            Self::Grant(changed) => changed.events(),
            Self::Token(changed, _) => changed.events(),
            Self::Label(changed) => changed.events(),
            Self::Lane(changed) => changed.events(),
            Self::Status(changed) => changed.events(),
            Self::Task(changed) => changed.events(),
        }
    }
}
