use super::{Handle, HandleTaken};
use crate::{ActorId, Changed, Name, events::EventData};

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

impl Actor {
    /// Makes the actor that causes the calculated events and the events of
    /// offline commands. A workspace has only one.
    #[must_use]
    pub fn system(id: ActorId) -> Changed<Self> {
        let handle = Handle::system();
        let display_name = handle.to_name();

        Self::new(id, handle, display_name, ActorKind::System)
    }

    /// Makes an active, internal actor. `handle_exists` says if the store
    /// already has an actor with this handle.
    ///
    /// # Errors
    ///
    /// Refuses a handle of a different actor. The handle `system` always
    /// belongs to the actor of [`Actor::system`].
    pub fn create(
        id: ActorId,
        handle: Handle,
        display_name: Name,
        kind: ActorKind,
        handle_exists: bool,
    ) -> Result<Changed<Self>, HandleTaken> {
        if handle_exists || handle == Handle::system() {
            return Err(HandleTaken(handle));
        }

        Ok(Self::new(id, handle, display_name, kind))
    }

    fn new(id: ActorId, handle: Handle, display_name: Name, kind: ActorKind) -> Changed<Self> {
        let actor = Self(StoredActor {
            id,
            handle,
            display_name,
            kind,
            origin: Origin::Internal,
            state: ActorState::Active,
        });

        Changed::new(actor.clone(), EventData::ActorCreated(actor))
    }

    /// Builds an actor that a store already contains.
    #[must_use]
    pub fn from_stored(stored: StoredActor) -> Self {
        Self(stored)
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
    use uuid::Uuid;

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

    #[test]
    fn a_handle_has_one_actor() {
        for (handle, handle_exists, permitted) in [
            ("greg", false, true),
            ("greg", true, false),
            ("system", false, false),
        ] {
            let created = Actor::create(
                ActorId::new(Uuid::from_u128(1)),
                Handle::new(handle).unwrap(),
                Name::new(handle).unwrap(),
                ActorKind::Human,
                handle_exists,
            );

            assert_eq!(created.is_ok(), permitted, "{handle}");
        }
    }
}
