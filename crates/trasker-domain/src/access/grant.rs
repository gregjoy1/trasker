use crate::{ActorId, Changed, GrantId, events::EventData};

/// How much a grant permits. A later level is higher, but `Submit` is not a
/// part of `Read` and `Comment`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// Create tasks, but not read the lane.
    Submit,
    /// Read objects and events.
    Read,
    /// `Read`, plus comments and questions.
    Comment,
    /// `Comment` and `Submit`, plus changes to tasks.
    Work,
    /// `Work`, plus the setup and the grants of the scope.
    Admin,
}

/// The part of the workspace that a grant covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Everything.
    Workspace,
}

/// A permission level of one actor in one scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    id: GrantId,
    actor: ActorId,
    level: Level,
    scope: Scope,
}

impl Grant {
    /// Gives an actor a level.
    #[must_use]
    pub fn give(id: GrantId, actor: ActorId, level: Level, scope: Scope) -> Changed<Self> {
        let grant = Self::from_stored(id, actor, level, scope);

        Changed::new(grant.clone(), EventData::GrantGiven(grant))
    }

    /// Builds a grant that a store already contains.
    #[must_use]
    pub fn from_stored(id: GrantId, actor: ActorId, level: Level, scope: Scope) -> Self {
        Self {
            id,
            actor,
            level,
            scope,
        }
    }

    /// The permanent identifier.
    #[must_use]
    pub fn id(&self) -> GrantId {
        self.id
    }

    /// The actor that has the grant.
    #[must_use]
    pub fn actor(&self) -> ActorId {
        self.actor
    }

    /// How much the grant permits.
    #[must_use]
    pub fn level(&self) -> Level {
        self.level
    }

    /// What the grant covers.
    #[must_use]
    pub fn scope(&self) -> Scope {
        self.scope
    }
}
