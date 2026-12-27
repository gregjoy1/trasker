use thiserror::Error;

use super::{Actor, AdminEnd, LastAdmin, WorkspaceAdmins};
use crate::{ActorId, Changed, GrantId, LaneId, ProjectId, Timestamp, events::EventData};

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
    /// One project, but not its tasks. Their lanes decide who can use them.
    Project(ProjectId),
}

impl Scope {
    /// The lane, if the scope is a lane.
    #[must_use]
    pub fn lane(self) -> Option<LaneId> {
        match self {
            Self::Lane(lane) => Some(lane),
            Self::Workspace | Self::Project(_) => None,
        }
    }

    /// The project, if the scope is a project.
    #[must_use]
    pub fn project(self) -> Option<ProjectId> {
        match self {
            Self::Project(project) => Some(project),
            Self::Workspace | Self::Lane(_) => None,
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
        if actor.is_system() {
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
    /// Refuses to end the access of the last workspace admin that has a usable
    /// token.
    pub fn revoke(
        &self,
        admins: &WorkspaceAdmins,
        now: Timestamp,
    ) -> Result<Changed<Self>, LastAdmin> {
        if self.is_revoked() {
            return Ok(Changed::existing(self.clone(), []));
        }

        // An actor has a level in a scope only one time, so no second grant keeps
        // it an admin.
        if (self.level(), self.scope()) == (Level::Admin, Scope::Workspace) {
            admins.check_without(now, AdminEnd::Grant, |actor, _| actor.id() == self.actor())?;
        }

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

/// The `system` actor can have no grants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("is the tracker itself, and it can have no grants. Select a different actor")]
pub struct GrantToSystem;

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::{
        Name, TokenId,
        access::{ActorKind, Handle, NewActor, NewToken, Origin, Token},
    };

    const NOW: Timestamp = Timestamp::from_unix_millis(1_000);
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
        let revoked = given.revoke(&none, NOW).unwrap();

        assert!(!revoked.is_new());
        assert!(revoked.object().is_revoked());
        assert_eq!(
            revoked.events(),
            [EventData::GrantRevoked(revoked.object().clone())]
        );

        let again = revoked.object().revoke(&none, NOW).unwrap();

        assert_eq!(
            (again.object(), again.events()),
            (revoked.object(), &[][..])
        );
        assert!(give(2, Level::Admin, LANE, &[revoked.object().clone()]).is_new());
    }

    #[test]
    fn only_a_grant_that_makes_the_last_admin_must_stay() {
        let actor = agent();
        let new = NewToken {
            id: TokenId::new(Uuid::from_u128(1)),
            name: None,
            kind: None,
            created_at: NOW,
            expires_at: None,
        };
        let token = Token::create(new, &actor).unwrap().object().clone();
        let admins = WorkspaceAdmins::new(vec![(actor, token)]);

        for (level, scope, permitted) in [
            (Level::Admin, Scope::Workspace, false),
            (Level::Work, Scope::Workspace, true),
            (Level::Admin, LANE, true),
        ] {
            let revoked = give(1, level, scope, &[]).object().revoke(&admins, NOW);

            assert_eq!(revoked.is_ok(), permitted, "{level:?} {scope:?}");
        }
    }

    #[test]
    fn the_system_actor_gets_no_grant() {
        let system = Actor::system(ActorId::new(Uuid::from_u128(9)));
        let given = Grant::give_if_missing(grant_id(1), system.object(), Level::Read, LANE, &[]);

        assert_eq!(given, Err(GrantToSystem));
    }
}
