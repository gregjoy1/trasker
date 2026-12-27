#![warn(clippy::wildcard_enum_match_arm)]

use super::{Access, Grant, Level, Scope};
use crate::{ActorId, LaneId, events::ObjectType};

/// The objects of one type that an actor can read, together with their events.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Readable {
    /// Every object of the type.
    All,
    /// Each object that has one of these facts now.
    Only {
        /// It belongs to this actor, or is this actor.
        actor: Option<ActorId>,
        /// It belongs to one of these lanes, or is one of them.
        lanes: Vec<LaneId>,
    },
    /// Each object between two tasks that are both in one of these lanes now.
    BetweenTasksIn(Vec<LaneId>),
    /// Each object of the workspace itself, and each one that belongs to one of
    /// these lanes now.
    WorkspaceAnd {
        /// The lanes.
        lanes: Vec<LaneId>,
    },
}

impl Readable {
    /// Says if the selection has this actor. The objects must be actors.
    #[must_use]
    pub fn has_actor(&self, actor: ActorId) -> bool {
        match self {
            Self::All => true,
            Self::Only {
                actor: readable, ..
            } => *readable == Some(actor),
            Self::BetweenTasksIn(_) | Self::WorkspaceAnd { .. } => false,
        }
    }

    /// Says if the selection has this grant. The objects must be grants.
    #[must_use]
    pub fn has_grant(&self, grant: &Grant) -> bool {
        match self {
            Self::All => true,
            Self::Only { actor, lanes } => {
                let lane = grant.scope().lane();

                *actor == Some(grant.actor()) || lane.is_some_and(|lane| lanes.contains(&lane))
            }
            Self::BetweenTasksIn(_) | Self::WorkspaceAnd { .. } => false,
        }
    }
}

impl Access {
    /// Says if an event about an object of this type shows which lane it
    /// concerns. A moved object brings its old events to its new readers, and
    /// they cannot always read its old lanes.
    ///
    /// `docs/design/access.md` gives the rule, in "Hidden lanes in an event".
    #[must_use]
    pub fn shows_lane_in_event(&self, object: ObjectType, lane: LaneId) -> bool {
        match object {
            // The scope says which access the actor got or lost.
            ObjectType::Grant => true,
            ObjectType::Workspace
            | ObjectType::Actor
            | ObjectType::Token
            | ObjectType::Label
            | ObjectType::Lane
            | ObjectType::Status
            | ObjectType::Task
            | ObjectType::Relation
            | ObjectType::Comment
            | ObjectType::Question => self.permits(Level::Read, Scope::Lane(lane)),
        }
    }

    /// The objects of a type whose events the actor `reader` can read, if it has
    /// this access. `lanes` is all lanes of the workspace.
    ///
    /// `docs/design/access.md` gives the rules, in "Who can read and create
    /// other objects".
    #[must_use]
    pub fn readable(&self, object: ObjectType, reader: ActorId, lanes: &[LaneId]) -> Readable {
        let is_admin = self.permits(Level::Admin, Scope::Workspace);
        let lanes_with = |level| {
            lanes
                .iter()
                .copied()
                .filter(|lane| self.permits(level, Scope::Lane(*lane)))
                .collect()
        };

        match object {
            ObjectType::Workspace => Readable::All,
            ObjectType::Label => Readable::WorkspaceAnd {
                lanes: lanes_with(Level::Read),
            },
            // `submit` shows a part of a lane, but its events have all of it.
            // A comment or a question belongs to the lane of its task.
            ObjectType::Lane
            | ObjectType::Status
            | ObjectType::Task
            | ObjectType::Comment
            | ObjectType::Question => Readable::Only {
                actor: None,
                lanes: lanes_with(Level::Read),
            },
            ObjectType::Relation => Readable::BetweenTasksIn(lanes_with(Level::Read)),
            ObjectType::Actor | ObjectType::Token | ObjectType::Grant if is_admin => Readable::All,
            // Each actor knows the names of the others, but not their events.
            ObjectType::Actor | ObjectType::Token => Readable::Only {
                actor: Some(reader),
                lanes: Vec::new(),
            },
            ObjectType::Grant => Readable::Only {
                actor: Some(reader),
                lanes: lanes_with(Level::Admin),
            },
        }
    }
}
