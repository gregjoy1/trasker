#![warn(clippy::wildcard_enum_match_arm)]

use trasker_domain::{
    ActorId, Changed, EventId, Timestamp,
    access::{Actor, Deactivated, Grant, Token, Workspace},
    collaboration::Comment,
    events::{Cause, EventData, SavedRequest},
    flow::{Lane, NewLane, Status},
    planning::Project,
    work::{ChangedStatus, Label, Relation, Task},
};

use crate::{Identifiers, access::SecretHash};

/// Everything that one command saves. All its events have the same time, and all
/// except the calculated ones have the same cause.
#[derive(Debug)]
pub struct Changes {
    cause: Cause,
    /// The actor that causes the calculated events.
    system: ActorId,
    pub(super) occurred_at: Timestamp,
    pub(super) objects: Vec<Change>,
    pub(super) events: Vec<NewEvent>,
    pub(super) request: Option<SavedRequest>,
}

/// A changed object, together with its events.
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "each name is the type of the object")]
#[expect(
    clippy::large_enum_variant,
    reason = "a command has few changes, and moves each one a few times"
)]
pub enum Change {
    Workspace(Changed<Workspace>),
    Actor(Changed<Actor>),
    Grant(Changed<Grant>),
    /// The hash is not a part of the token, so no event can contain it.
    NewToken(Changed<Token>, SecretHash),
    /// The hash of a token never changes.
    RevokedToken(Changed<Token>),
    Label(Changed<Label>),
    Lane(Changed<Lane>),
    Status(Changed<Status>),
    Project(Changed<Project>),
    Task(Changed<Task>),
    Relation(Changed<Relation>),
    Comment(Changed<Comment>),
}

/// An event that has no number yet.
#[derive(Clone, Debug)]
pub struct NewEvent {
    pub(super) id: EventId,
    pub(super) data: EventData,
    /// The event that started the calculation of this one. The events of the
    /// caller have none.
    pub(super) calculated_from: Option<EventId>,
}

impl Changes {
    /// Starts the changes of one command of the `system` actor.
    #[must_use]
    pub fn new(cause: Cause, occurred_at: Timestamp) -> Self {
        let system = cause.actor;

        Self::of_caller(cause, system, occurred_at)
    }

    /// Starts the changes of a command that an actor sent. `system` is the
    /// `system` actor, which causes the calculated events.
    pub(crate) fn of_caller(cause: Cause, system: ActorId, occurred_at: Timestamp) -> Self {
        Self {
            cause,
            system,
            occurred_at,
            objects: Vec::new(),
            events: Vec::new(),
            request: None,
        }
    }

    /// Adds a change after the others. The events get their numbers in this
    /// order, and each calculated event comes directly after its cause. A change
    /// without an event changed nothing, so the store does not get it.
    pub fn add(&mut self, ids: &dyn Identifiers, change: Change) {
        self.add_events(ids, change, None);
    }

    /// Does the work of `add`. With `started_by`, the tracker makes the change as
    /// an effect of that event. Gives the first event of the change.
    fn add_events(
        &mut self,
        ids: &dyn Identifiers,
        change: Change,
        started_by: Option<EventId>,
    ) -> Option<EventId> {
        let mut events = match &change {
            Change::Workspace(changed) => new_events(ids, changed),
            Change::Actor(changed) => new_events(ids, changed),
            Change::Grant(changed) => new_events(ids, changed),
            Change::NewToken(changed, _) | Change::RevokedToken(changed) => {
                new_events(ids, changed)
            }
            Change::Label(changed) => new_events(ids, changed),
            Change::Lane(changed) => new_events(ids, changed),
            Change::Status(changed) => new_events(ids, changed),
            Change::Project(changed) => new_events(ids, changed),
            Change::Task(changed) => new_events(ids, changed),
            Change::Relation(changed) => new_events(ids, changed),
            Change::Comment(changed) => new_events(ids, changed),
        };

        let first = events.first()?.id;

        for event in &mut events {
            event.calculated_from = event.calculated_from.or(started_by);
        }

        self.events.extend(events);
        self.objects.push(change);

        Some(first)
    }

    /// Says that the command changes no object.
    pub(crate) fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    /// The cause of one of the events. A calculated event has only the event
    /// that started it: the session, the token and the `request_id` are there.
    pub(super) fn cause_of(&self, event: &NewEvent) -> Cause {
        match event.calculated_from {
            Some(cause) => Cause {
                caused_by: Some(cause),
                ..Cause::system(self.system)
            },
            None => self.cause.clone(),
        }
    }

    /// Saves the `request_id` of the command, and names it in all its events
    /// except the calculated ones.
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

    /// Adds a task with a new status, after the sub-tasks that the command cancels.
    pub(crate) fn add_changed_status(&mut self, ids: &dyn Identifiers, changed: ChangedStatus) {
        let ChangedStatus { canceled, task } = changed;

        for changed in canceled.into_iter().chain([task]) {
            self.add(ids, Change::Task(changed));
        }
    }

    /// Adds a deactivated actor, and then the tasks that the tracker releases
    /// because of it.
    pub(crate) fn add_deactivated(&mut self, ids: &dyn Identifiers, deactivated: Deactivated) {
        let Deactivated { actor, released } = deactivated;
        let deactivation = self.add_events(ids, Change::Actor(actor), None);

        for task in released {
            self.add_events(ids, Change::Task(task), deactivation);
        }
    }
}

fn new_events<T>(ids: &dyn Identifiers, changed: &Changed<T>) -> Vec<NewEvent> {
    let new = |data: &EventData, calculated_from| NewEvent {
        id: EventId::new(ids.next()),
        data: data.clone(),
        calculated_from,
    };

    changed
        .events_with_effects()
        .flat_map(|(data, effects)| {
            let event = new(data, None);
            let effects: Vec<_> = effects
                .into_iter()
                .map(|effect| new(effect, Some(event.id)))
                .collect();

            [event].into_iter().chain(effects)
        })
        .collect()
}
