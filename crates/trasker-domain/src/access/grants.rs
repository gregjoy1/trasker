use super::{Grant, Level, Scope, Scopes};
use crate::{
    ActorId, LaneId,
    events::ObjectType,
    flow::{Lane, Status},
    planning::Project,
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

impl Guarded for Status {
    fn scope(&self) -> Scope {
        Scope::Lane(self.lane())
    }

    /// `submit` also shows the statuses of the lane.
    fn is_visible(&self, access: &Access) -> bool {
        access.sight_of(self.lane()).is_some()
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
            scope @ (Scope::Lane(_) | Scope::Project(_)) => access.permits(Level::Read, scope),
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

impl Guarded for Project {
    fn scope(&self) -> Scope {
        Scope::Project(self.id())
    }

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

    /// Says if the actor `reader` can know that a grant exists. An actor that
    /// lost its access to a lane or a project still reads the events of its grant
    /// there. But a grant itself shows the key of the lane or the name of the
    /// project, so it is then hidden.
    #[must_use]
    pub fn shows_grant(&self, reader: ActorId, grant: &Grant) -> bool {
        let scope = grant.scope();
        let shows_scope = match scope {
            Scope::Workspace => true,
            Scope::Lane(lane) => self.sight_of(lane).is_some(),
            // `submit` shows no other part of a project.
            Scope::Project(_) => {
                self.permits(Level::Submit, scope) || self.permits(Level::Read, scope)
            }
        };
        let scopes = Scopes {
            lanes: scope.lane().into_iter().collect(),
            projects: scope.project().into_iter().collect(),
        };

        shows_scope
            && self
                .readable(ObjectType::Grant, reader, &scopes)
                .has_grant(grant)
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
    use crate::{GrantId, ProjectId, access::StoredGrant};

    const HERE: LaneId = LaneId::new(Uuid::from_u128(1));
    const ELSEWHERE: LaneId = LaneId::new(Uuid::from_u128(2));
    const PROJECT: Scope = Scope::Project(ProjectId::new(Uuid::from_u128(1)));
    const OTHER_PROJECT: Scope = Scope::Project(ProjectId::new(Uuid::from_u128(2)));

    fn access(grants: &[(Level, Scope)]) -> Access {
        let id = Uuid::from_u128(9);

        Access::new(
            grants
                .iter()
                .map(|(level, scope)| {
                    Grant::from_stored(StoredGrant {
                        id: GrantId::new(id),
                        actor: ActorId::new(id),
                        level: *level,
                        scope: *scope,
                        is_revoked: false,
                    })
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

    /// The identifiers of the lane and the project are equal here.
    #[test]
    fn a_grant_of_a_project_covers_no_lane_and_the_reverse() {
        let workspace = access(&[(Level::Admin, Scope::Workspace)]);
        let lane = access(&[(Level::Admin, Scope::Lane(HERE))]);
        let project = access(&[(Level::Admin, PROJECT)]);

        assert!(workspace.permits(Level::Admin, PROJECT));
        assert!(project.permits(Level::Admin, PROJECT));

        for needed in [Level::Submit, Level::Read] {
            assert!(!lane.permits(needed, PROJECT));

            for scope in [Scope::Lane(HERE), OTHER_PROJECT, Scope::Workspace] {
                assert!(!project.permits(needed, scope), "{scope:?}");
            }
        }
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

    #[test]
    fn only_read_shows_a_lane_in_the_events_of_a_task_but_a_grant_names_its_scope() {
        for (level, scope, visible) in [
            (Level::Submit, Scope::Lane(HERE), false),
            (Level::Read, Scope::Lane(HERE), true),
            (Level::Read, Scope::Workspace, true),
            (Level::Admin, Scope::Lane(ELSEWHERE), false),
        ] {
            let access = access(&[(level, scope)]);

            for object in [
                ObjectType::Task,
                ObjectType::Relation,
                ObjectType::Comment,
                ObjectType::Question,
                ObjectType::Artifact,
            ] {
                assert_eq!(
                    access.shows_lane_in_event(object, HERE),
                    visible,
                    "{level:?} {scope:?} {object:?}"
                );
            }

            assert!(access.shows_lane_in_event(ObjectType::Grant, HERE));
        }
    }

    #[test]
    fn a_grant_shows_itself_to_its_actor_and_to_the_admins_of_its_scope() {
        let [owner, other] = [9, 8].map(|id| ActorId::new(Uuid::from_u128(id)));
        let grant = |scope| access(&[(Level::Read, scope)]).grants[0].clone();
        let (here, workspace) = (Scope::Lane(HERE), Scope::Workspace);

        for (reader, grants, scope, visible) in [
            (owner, &[(Level::Read, here)][..], here, true),
            // It lost the grant, and no longer sees the lane.
            (owner, &[], here, false),
            (owner, &[], workspace, true),
            (other, &[(Level::Work, workspace)], here, false),
            (other, &[(Level::Admin, here)], here, true),
            (other, &[(Level::Admin, here)], workspace, false),
            (
                other,
                &[(Level::Admin, Scope::Lane(ELSEWHERE))],
                here,
                false,
            ),
            (other, &[(Level::Admin, workspace)], here, true),
            (other, &[(Level::Admin, workspace)], workspace, true),
            (owner, &[(Level::Read, PROJECT)], PROJECT, true),
            (owner, &[(Level::Submit, PROJECT)], PROJECT, true),
            (owner, &[], PROJECT, false),
            (other, &[(Level::Work, PROJECT)], PROJECT, false),
            (other, &[(Level::Admin, PROJECT)], PROJECT, true),
            (other, &[(Level::Admin, OTHER_PROJECT)], PROJECT, false),
            (other, &[(Level::Admin, here)], PROJECT, false),
        ] {
            assert_eq!(
                access(grants).shows_grant(reader, &grant(scope)),
                visible,
                "{reader} {grants:?} {scope:?}"
            );
        }
    }
}
