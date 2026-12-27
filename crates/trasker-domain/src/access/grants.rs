use super::{Grant, Level, Scope};
use crate::{
    LaneId,
    flow::Lane,
    work::{Label, SavedTask},
};

/// Everything that one actor can do: the sum of its grants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Access {
    grants: Vec<Grant>,
}

/// How much of a lane an actor sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneSight {
    /// Everything in the lane.
    Full,
    /// Only the name, the key and the statuses, which `submit` needs.
    ForSubmit,
}

/// An object that only some actors can see.
pub trait Guarded {
    /// Where an actor needs a level to use the object.
    fn scope(&self) -> Scope;

    /// Says if the actor can know that the object exists.
    fn is_visible(&self, access: &Access) -> bool;
}

impl Guarded for Lane {
    fn scope(&self) -> Scope {
        Scope::Lane(self.id())
    }

    fn is_visible(&self, access: &Access) -> bool {
        access.sight_of(self.id()).is_some()
    }
}

impl Guarded for Label {
    fn scope(&self) -> Scope {
        self.scope()
    }

    /// Each actor knows the labels of the workspace. `submit` does not show the
    /// labels of a lane.
    fn is_visible(&self, access: &Access) -> bool {
        match self.scope() {
            Scope::Workspace => true,
            scope @ Scope::Lane(_) => access.permits(Level::Read, scope),
        }
    }
}

impl Guarded for SavedTask {
    fn scope(&self) -> Scope {
        Scope::Lane(self.task.lane())
    }

    /// `submit` shows the lane, but no task in it.
    fn is_visible(&self, access: &Access) -> bool {
        access.permits(Level::Read, self.scope())
    }
}

impl Access {
    /// Makes the access of the actor that has these grants.
    #[must_use]
    pub fn new(grants: Vec<Grant>) -> Self {
        Self { grants }
    }

    /// Says if the actor has no grants at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.grants.is_empty()
    }

    /// Says if the actor has a level in a scope.
    #[must_use]
    pub fn permits(&self, needed: Level, scope: Scope) -> bool {
        self.grants
            .iter()
            .any(|grant| grant.level().includes(needed) && grant.scope().covers(scope))
    }

    /// How much of a lane the actor sees. For `None`, the lane must look
    /// missing.
    #[must_use]
    pub fn sight_of(&self, lane: LaneId) -> Option<LaneSight> {
        if self.permits(Level::Read, Scope::Lane(lane)) {
            return Some(LaneSight::Full);
        }

        self.permits(Level::Submit, Scope::Lane(lane))
            .then_some(LaneSight::ForSubmit)
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::{ActorId, GrantId};

    const HERE: LaneId = LaneId::new(Uuid::from_u128(1));
    const ELSEWHERE: LaneId = LaneId::new(Uuid::from_u128(2));

    fn access(grants: &[(Level, Scope)]) -> Access {
        let id = Uuid::from_u128(9);

        Access::new(
            grants
                .iter()
                .map(|(level, scope)| {
                    Grant::from_stored(GrantId::new(id), ActorId::new(id), *level, *scope)
                })
                .collect(),
        )
    }

    #[test]
    fn a_level_permits_what_the_design_says() {
        use Level::{Admin, Comment, Read, Submit, Work};

        for (has, permits) in [
            (Submit, &[Submit][..]),
            (Read, &[Read]),
            (Comment, &[Read, Comment]),
            (Work, &[Submit, Read, Comment, Work]),
            (Admin, &[Submit, Read, Comment, Work, Admin]),
        ] {
            for needed in [Submit, Read, Comment, Work, Admin] {
                assert_eq!(
                    access(&[(has, Scope::Workspace)]).permits(needed, Scope::Workspace),
                    permits.contains(&needed),
                    "{has:?} for {needed:?}"
                );
            }
        }
    }

    #[test]
    fn a_grant_of_the_workspace_covers_each_lane_but_not_the_reverse() {
        let workspace = access(&[(Level::Admin, Scope::Workspace)]);
        let lane = access(&[(Level::Admin, Scope::Lane(HERE))]);

        assert!(workspace.permits(Level::Admin, Scope::Lane(HERE)));
        assert!(lane.permits(Level::Admin, Scope::Lane(HERE)));
        assert!(!lane.permits(Level::Submit, Scope::Lane(ELSEWHERE)));
        assert!(!lane.permits(Level::Submit, Scope::Workspace));
    }

    #[test]
    fn an_actor_has_the_sum_of_its_grants() {
        let both = access(&[
            (Level::Submit, Scope::Lane(HERE)),
            (Level::Comment, Scope::Workspace),
        ]);

        assert!(both.permits(Level::Submit, Scope::Lane(HERE)));
        assert!(both.permits(Level::Comment, Scope::Lane(HERE)));
        assert!(!both.permits(Level::Work, Scope::Lane(HERE)));
    }

    #[test]
    fn submit_shows_only_a_part_of_a_lane() {
        for (grants, sight) in [
            (&[][..], None),
            (
                &[(Level::Submit, Scope::Lane(HERE))],
                Some(LaneSight::ForSubmit),
            ),
            (&[(Level::Read, Scope::Lane(HERE))], Some(LaneSight::Full)),
            (&[(Level::Work, Scope::Workspace)], Some(LaneSight::Full)),
            (&[(Level::Admin, Scope::Lane(ELSEWHERE))], None),
        ] {
            assert_eq!(access(grants).sight_of(HERE), sight, "{grants:?}");
        }
    }
}
