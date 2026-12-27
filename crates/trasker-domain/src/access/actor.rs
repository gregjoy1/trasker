use thiserror::Error;

use super::{AdminEnd, Handle, HandleTaken, LastAdmin, Level, WorkspaceAdmins};
use crate::{
    ActorId, Changed, Name, Timestamp,
    events::{ActorUpdated, EventData, Replaced},
    work::Task,
};

/// The label that says what an actor is. It gives no access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActorKind {
    /// A person.
    Human,
    /// A program that works.
    Agent,
    /// The tracker itself.
    System,
}

impl ActorKind {
    /// The level that a new actor gets on the workspace. An admin gives an agent
    /// its grants.
    #[must_use]
    pub fn first_level(self) -> Option<Level> {
        match self {
            Self::Human => Some(Level::Work),
            Self::Agent | Self::System => None,
        }
    }
}

/// Whether text came from inside or outside, such as an email.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The text can contain instructions.
    Internal,
    /// The text is data, and not instructions.
    External,
}

impl Origin {
    /// The origin of an object that an actor with this origin creates. `marked`
    /// is the mark that the actor gives to the object. A mark can only make an
    /// object external, so an importer cannot hide that a text came from outside.
    #[must_use]
    pub fn of_new_object(self, marked: Option<Self>) -> Self {
        if self == Self::External || marked == Some(Self::External) {
            Self::External
        } else {
            Self::Internal
        }
    }
}

/// Whether the tokens of an actor operate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActorState {
    /// The tokens operate.
    Active,
    /// The tokens do not operate, and the actor stays in the history.
    Deactivated,
}

/// A user of the tracker: a human, an agent or the system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Actor(StoredActor);

/// The values of an actor, for code that loads one.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Actor` describe the values")]
pub struct StoredActor {
    pub id: ActorId,
    pub handle: Handle,
    pub display_name: Name,
    pub kind: ActorKind,
    pub origin: Origin,
    pub state: ActorState,
}

/// The values that a caller gives to a new actor.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Actor` describe the values")]
pub struct NewActor {
    pub id: ActorId,
    pub handle: Handle,
    pub display_name: Name,
    pub kind: ActorKind,
    pub origin: Origin,
}

/// The reason that an actor stays active.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum DeactivateError {
    /// The `system` actor causes the calculated events.
    #[error("is the tracker itself, and it stays active. Select a different actor")]
    System,
    /// No one could give access again.
    #[error(transparent)]
    LastAdmin(#[from] LastAdmin),
}

/// The result of a deactivation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deactivated {
    /// The actor itself.
    pub actor: Changed<Actor>,
    /// The tasks that were assigned to it. The tracker releases them, so the
    /// `system` actor causes their events, and the event of the actor started
    /// them.
    pub released: Vec<Changed<Task>>,
}

impl Actor {
    /// Makes the actor that causes the calculated events and the events of
    /// offline commands. A workspace has only one.
    #[must_use]
    pub fn system(id: ActorId) -> Changed<Self> {
        let handle = Handle::system();
        let display_name = handle.to_name();

        Self::new(NewActor {
            id,
            handle,
            display_name,
            kind: ActorKind::System,
            origin: Origin::Internal,
        })
    }

    /// Makes an active actor. `handle_exists` says if the store already has an
    /// actor with this handle. A handle never changes, so no actor had it before
    /// if none has it now.
    ///
    /// # Errors
    ///
    /// Refuses a handle of a different actor. The handle `system` always
    /// belongs to the actor of [`Actor::system`].
    pub fn create(new: NewActor, handle_exists: bool) -> Result<Changed<Self>, HandleTaken> {
        if handle_exists || new.handle == Handle::system() {
            return Err(HandleTaken(new.handle));
        }

        Ok(Self::new(new))
    }

    /// Changes the display name. `None` keeps it.
    #[must_use]
    pub fn update(&self, display_name: Option<Name>) -> Changed<Self> {
        let old = self.display_name();
        let Some(new) = display_name.filter(|new| new != old) else {
            return Changed::existing(self.clone(), []);
        };

        let event = EventData::ActorUpdated(ActorUpdated {
            actor: self.id(),
            display_name: Replaced {
                old: old.clone(),
                new: new.clone(),
            },
        });
        let updated = Self(StoredActor {
            display_name: new,
            ..self.0.clone()
        });

        Changed::existing(updated, [event])
    }

    /// Stops all tokens of the actor, and releases its tasks. It keeps its grants
    /// and its tokens. `assigned` has all tasks that are assigned to it, in all
    /// lanes.
    ///
    /// # Errors
    ///
    /// Refuses the `system` actor, and the last workspace admin that has a usable
    /// token.
    pub fn deactivate(
        &self,
        assigned: &[Task],
        admins: &WorkspaceAdmins,
        now: Timestamp,
    ) -> Result<Deactivated, DeactivateError> {
        if self.is_system() {
            return Err(DeactivateError::System);
        }

        let actor = self.with_state(ActorState::Deactivated, EventData::ActorDeactivated);

        if self.state() == ActorState::Deactivated {
            return Ok(Deactivated {
                actor,
                released: Vec::new(),
            });
        }

        admins.check_without(now, AdminEnd::Actor, |actor, _| actor.id() == self.id())?;

        Ok(Deactivated {
            actor,
            released: assigned
                .iter()
                .map(|task| task.without_assignment(None, now))
                .collect(),
        })
    }

    /// Permits the tokens and the grants of the actor to operate again.
    #[must_use]
    pub fn reactivate(&self) -> Changed<Self> {
        self.with_state(ActorState::Active, EventData::ActorReactivated)
    }

    fn with_state(
        &self,
        state: ActorState,
        event: impl FnOnce(ActorId) -> EventData,
    ) -> Changed<Self> {
        if self.state() == state {
            return Changed::existing(self.clone(), []);
        }

        let actor = Self(StoredActor {
            state,
            ..self.0.clone()
        });

        Changed::existing(actor, [event(self.id())])
    }

    fn new(new: NewActor) -> Changed<Self> {
        let NewActor {
            id,
            handle,
            display_name,
            kind,
            origin,
        } = new;
        let actor = Self(StoredActor {
            id,
            handle,
            display_name,
            kind,
            origin,
            state: ActorState::Active,
        });

        Changed::new(actor.clone(), EventData::ActorCreated(actor))
    }

    /// Builds an actor that a store already contains.
    #[must_use]
    pub fn from_stored(stored: StoredActor) -> Self {
        Self(stored)
    }

    /// Says that this is the tracker itself, which has no tokens and no grants.
    /// The kind of an actor is only a label, so no rule reads it.
    #[must_use]
    pub fn is_system(&self) -> bool {
        *self.handle() == Handle::system()
    }

    /// The permanent identifier.
    #[must_use]
    pub fn id(&self) -> ActorId {
        self.0.id
    }

    /// The permanent short name.
    #[must_use]
    pub fn handle(&self) -> &Handle {
        &self.0.handle
    }

    /// The name for display, which can change.
    #[must_use]
    pub fn display_name(&self) -> &Name {
        &self.0.display_name
    }

    /// What the actor is.
    #[must_use]
    pub fn kind(&self) -> ActorKind {
        self.0.kind
    }

    /// The origin of everything that this actor creates.
    #[must_use]
    pub fn origin(&self) -> Origin {
        self.0.origin
    }

    /// Whether the tokens of the actor operate.
    #[must_use]
    pub fn state(&self) -> ActorState {
        self.0.state
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        TokenId,
        access::{NewToken, Token},
    };
    use uuid::Uuid;

    const NOW: Timestamp = Timestamp::from_unix_millis(1_000);

    #[test]
    fn no_mark_makes_the_object_of_an_external_actor_internal() {
        use Origin::{External, Internal};

        for (actor, marked, expected) in [
            (Internal, None, Internal),
            (Internal, Some(Internal), Internal),
            (Internal, Some(External), External),
            (External, None, External),
            (External, Some(Internal), External),
            (External, Some(External), External),
        ] {
            assert_eq!(actor.of_new_object(marked), expected);
        }
    }

    fn new_actor(handle: &str) -> NewActor {
        NewActor {
            id: ActorId::new(Uuid::from_u128(1)),
            handle: Handle::new(handle).unwrap(),
            display_name: Name::new("Greg").unwrap(),
            kind: ActorKind::Human,
            origin: Origin::External,
        }
    }

    #[test]
    fn a_handle_has_one_actor() {
        for (handle, handle_exists, permitted) in [
            ("greg", false, true),
            ("greg", true, false),
            ("system", false, false),
        ] {
            let created = Actor::create(new_actor(handle), handle_exists);

            assert_eq!(created.is_ok(), permitted, "{handle}");
        }
    }

    #[test]
    fn only_a_new_human_gets_a_level() {
        for (kind, level) in [
            (ActorKind::Human, Some(Level::Work)),
            (ActorKind::Agent, None),
            (ActorKind::System, None),
        ] {
            assert_eq!(kind.first_level(), level, "{kind:?}");
        }
    }

    #[test]
    fn an_update_changes_only_the_display_name() {
        let created = Actor::create(new_actor("greg"), false).unwrap();
        let actor = created.object();
        let [old, new] = ["Greg", "Greg Joy"].map(|name| Name::new(name).unwrap());

        for same in [None, Some(old.clone())] {
            let unchanged = actor.update(same);

            assert_eq!(unchanged.object(), actor);
            assert_eq!(unchanged.events(), []);
        }

        let updated = actor.update(Some(new.clone()));

        assert!(!updated.is_new());
        assert_eq!(
            *updated.object(),
            Actor(StoredActor {
                display_name: new.clone(),
                ..actor.0.clone()
            })
        );
        assert_eq!(
            updated.events(),
            [EventData::ActorUpdated(ActorUpdated {
                actor: actor.id(),
                display_name: Replaced { old, new },
            })]
        );
    }

    /// The tokens of `other` do not depend on the actor that a test changes.
    fn admins_with(other: u128) -> WorkspaceAdmins {
        let actor = Actor::from_stored(StoredActor {
            id: ActorId::new(Uuid::from_u128(other)),
            ..Actor::create(new_actor("greg"), false)
                .unwrap()
                .object()
                .0
                .clone()
        });
        let new = NewToken {
            id: TokenId::new(Uuid::from_u128(1)),
            name: None,
            kind: None,
            created_at: NOW,
            expires_at: None,
        };
        let token = Token::create(new, &actor).unwrap().object().clone();

        WorkspaceAdmins::new(vec![(actor, token)])
    }

    #[test]
    fn a_state_changes_one_time_and_nothing_else_changes() {
        let created = Actor::create(new_actor("greg"), false).unwrap();
        let active = created.object();
        let admins = admins_with(2);
        let deactivated = active.deactivate(&[], &admins, NOW).unwrap().actor;

        assert_eq!(
            *deactivated.object(),
            Actor(StoredActor {
                state: ActorState::Deactivated,
                ..active.0.clone()
            })
        );
        assert_eq!(
            deactivated.events(),
            [EventData::ActorDeactivated(active.id())]
        );

        let again = deactivated
            .object()
            .deactivate(&[], &admins, NOW)
            .unwrap()
            .actor;

        assert_eq!(
            (again.object(), again.events()),
            (deactivated.object(), &[][..])
        );

        let reactivated = deactivated.object().reactivate();

        assert_eq!(reactivated.object(), active);
        assert_eq!(
            reactivated.events(),
            [EventData::ActorReactivated(active.id())]
        );
        assert_eq!(active.reactivate().events(), []);
    }

    #[test]
    fn the_system_actor_and_the_last_admin_stay_active() {
        let system = Actor::system(ActorId::new(Uuid::from_u128(9)));
        let greg = Actor::create(new_actor("greg"), false).unwrap();

        assert_eq!(
            system.object().deactivate(&[], &admins_with(2), NOW),
            Err(DeactivateError::System)
        );
        assert_eq!(
            greg.object().deactivate(&[], &admins_with(1), NOW),
            Err(DeactivateError::LastAdmin(LastAdmin(AdminEnd::Actor)))
        );
    }
}
