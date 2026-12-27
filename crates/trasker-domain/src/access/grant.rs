use thiserror::Error;

use super::{Actor, Handle};
use crate::{ActorId, Changed, GrantId, LaneId, events::EventData};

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

impl Level {
    /// Says if an actor with this level can do what the other one permits.
    #[must_use]
    pub fn includes(self, needed: Self) -> bool {
        match self {
            Self::Submit => needed == Self::Submit,
            Self::Read => needed == Self::Read,
            Self::Comment => matches!(needed, Self::Read | Self::Comment),
            Self::Work => needed != Self::Admin,
            Self::Admin => true,
        }
    }
}

/// The part of the workspace that a grant covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Everything.
    Workspace,
    /// One lane and its tasks.
    Lane(LaneId),
}

impl Scope {
    /// The lane, if the scope is a lane.
    #[must_use]
    pub fn lane(self) -> Option<LaneId> {
        match self {
            Self::Workspace => None,
            Self::Lane(lane) => Some(lane),
        }
    }

    /// Says if a grant in this scope applies in the other one.
    #[must_use]
    pub fn covers(self, other: Self) -> bool {
        self == Self::Workspace || self == other
    }
}

/// A level of one actor in one scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant(StoredGrant);

/// The values of a grant, for code that loads one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Grant` describe the values")]
pub struct StoredGrant {
    pub id: GrantId,
    pub actor: ActorId,
    pub level: Level,
    pub scope: Scope,
    pub is_revoked: bool,
}

impl Grant {
    /// Gives a level that the actor cannot have yet, because the actor or the
    /// scope is new.
    #[must_use]
    pub fn give(id: GrantId, actor: ActorId, level: Level, scope: Scope) -> Changed<Self> {
        let grant = Self(StoredGrant {
            id,
            actor,
            level,
            scope,
            is_revoked: false,
        });

        Changed::new(grant.clone(), EventData::GrantGiven(grant))
    }

    /// Gives a level to an actor that exists. `held` is the grants that the
    /// actor has now. If one of them has the same level and scope, nothing
    /// changes, and the result is that grant.
    ///
    /// # Errors
    ///
    /// Refuses the `system` actor. It has no token, so it can use no access.
    pub fn give_if_missing(
        id: GrantId,
        actor: &Actor,
        level: Level,
        scope: Scope,
        held: &[Self],
    ) -> Result<Changed<Self>, GrantToSystem> {
        if *actor.handle() == Handle::system() {
            return Err(GrantToSystem);
        }

        let same = held.iter().find(|grant| {
            !grant.is_revoked()
                && (grant.actor(), grant.level(), grant.scope()) == (actor.id(), level, scope)
        });

        Ok(match same {
            Some(grant) => Changed::existing(grant.clone(), []),
            None => Self::give(id, actor.id(), level, scope),
        })
    }

    /// Ends the grant. A grant that ended before does not change.
    ///
    /// # Errors
    ///
    /// Refuses to end the grant of the last workspace admin.
    pub fn revoke(&self, admins: &WorkspaceAdmins) -> Result<Changed<Self>, LastAdmin> {
        if self.is_revoked() {
            return Ok(Changed::existing(self.clone(), []));
        }

        admins.check_without(self)?;

        let revoked = Self(StoredGrant {
            is_revoked: true,
            ..self.0
        });

        Ok(Changed::existing(
            revoked.clone(),
            [EventData::GrantRevoked(revoked)],
        ))
    }

    /// Builds a grant that a store already contains.
    #[must_use]
    pub fn from_stored(stored: StoredGrant) -> Self {
        Self(stored)
    }

    /// The permanent identifier.
    #[must_use]
    pub fn id(&self) -> GrantId {
        self.0.id
    }

    /// The actor that has the grant.
    #[must_use]
    pub fn actor(&self) -> ActorId {
        self.0.actor
    }

    /// How much the grant permits.
    #[must_use]
    pub fn level(&self) -> Level {
        self.0.level
    }

    /// What the grant covers.
    #[must_use]
    pub fn scope(&self) -> Scope {
        self.0.scope
    }

    /// Says that the grant gives no access now.
    #[must_use]
    pub fn is_revoked(&self) -> bool {
        self.0.is_revoked
    }
}

/// The grants of `admin` on the workspace that active actors have now. Without
/// one, no one could give access again, so each command that can end the last
/// one must ask here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceAdmins(Vec<Grant>);

impl WorkspaceAdmins {
    /// `grants` must be all grants of the workspace that fit.
    #[must_use]
    pub fn new(grants: Vec<Grant>) -> Self {
        Self(grants)
    }

    /// Checks that a workspace admin stays if this grant ends. A grant that
    /// makes no one an admin can always end.
    fn check_without(&self, ended: &Grant) -> Result<(), LastAdmin> {
        let (ending, staying): (Vec<_>, Vec<_>) =
            self.0.iter().partition(|grant| grant.id() == ended.id());

        if !ending.is_empty() && staying.is_empty() {
            return Err(LastAdmin);
        }

        Ok(())
    }
}

/// The change would leave the workspace without an active admin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("the workspace must keep an active actor with admin")]
pub struct LastAdmin;

/// The `system` actor can have no grants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("is the tracker itself, and it can have no grants. Select a different actor")]
pub struct GrantToSystem;

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::{
        Name,
        access::{ActorKind, NewActor, Origin},
    };

    const LANE: Scope = Scope::Lane(LaneId::new(Uuid::from_u128(1)));

    fn grant_id(id: u128) -> GrantId {
        GrantId::new(Uuid::from_u128(id))
    }

    fn agent() -> Actor {
        let new = NewActor {
            id: ActorId::new(Uuid::from_u128(1)),
            handle: Handle::new("agent").unwrap(),
            display_name: Name::new("Agent").unwrap(),
            kind: ActorKind::Agent,
            origin: Origin::Internal,
        };

        Actor::create(new, false).unwrap().object().clone()
    }

    fn give(id: u128, level: Level, scope: Scope, held: &[Grant]) -> Changed<Grant> {
        Grant::give_if_missing(grant_id(id), &agent(), level, scope, held).unwrap()
    }

    #[test]
    fn a_second_equal_grant_changes_nothing_and_a_different_one_is_added() {
        let first = give(1, Level::Read, LANE, &[]);
        let held = [first.object().clone()];

        assert!(first.is_new());
        assert_eq!(first.events(), [EventData::GrantGiven(held[0].clone())]);

        let same = give(2, Level::Read, LANE, &held);

        assert_eq!((same.object(), same.events()), (&held[0], &[][..]));

        for (level, scope) in [(Level::Submit, LANE), (Level::Read, Scope::Workspace)] {
            let other = give(2, level, scope, &held);

            assert!(other.is_new());
            assert_eq!(other.object().id(), grant_id(2));
        }
    }

    #[test]
    fn a_grant_ends_one_time_and_can_be_given_again() {
        let given = give(1, Level::Admin, LANE, &[]).object().clone();
        let none = WorkspaceAdmins::new(Vec::new());
        let revoked = given.revoke(&none).unwrap();

        assert!(!revoked.is_new());
        assert!(revoked.object().is_revoked());
        assert_eq!(
            revoked.events(),
            [EventData::GrantRevoked(revoked.object().clone())]
        );

        let again = revoked.object().revoke(&none).unwrap();

        assert_eq!(
            (again.object(), again.events()),
            (revoked.object(), &[][..])
        );
        assert!(give(2, Level::Admin, LANE, &[revoked.object().clone()]).is_new());
    }

    #[test]
    fn the_last_workspace_admin_stays() {
        let [first, second] = [1, 2].map(|id| {
            give(id, Level::Admin, Scope::Workspace, &[])
                .object()
                .clone()
        });
        let work = give(3, Level::Work, Scope::Workspace, &[]).object().clone();
        let both = WorkspaceAdmins::new(vec![first.clone(), second.clone()]);
        let one = WorkspaceAdmins::new(vec![first.clone()]);

        assert!(first.revoke(&both).is_ok());
        assert_eq!(first.revoke(&one), Err(LastAdmin));
        // The actor of the second one is not active, so it is not an admin.
        assert!(second.revoke(&one).is_ok());
        assert!(work.revoke(&one).is_ok());
    }

    #[test]
    fn the_system_actor_gets_no_grant() {
        let system = Actor::system(ActorId::new(Uuid::from_u128(9)));
        let given = Grant::give_if_missing(grant_id(1), system.object(), Level::Read, LANE, &[]);

        assert_eq!(given, Err(GrantToSystem));
    }
}
