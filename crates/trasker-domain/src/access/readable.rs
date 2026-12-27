#![warn(clippy::wildcard_enum_match_arm)]

use super::{Access, Grant, Level, Scope};
use crate::{ActorId, LaneId, ProjectId, events::ObjectType};

/// All lanes and all projects of the workspace.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(missing_docs, reason = "the names say what the values are")]
pub struct Scopes {
    pub lanes: Vec<LaneId>,
    pub projects: Vec<ProjectId>,
}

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
        /// It belongs to one of these projects, or is one of them.
        projects: Vec<ProjectId>,
    },
    /// Each task in one of these lanes now. An event about the project of the task
    /// must also name one of these projects.
    Tasks {
        /// The lanes.
        lanes: Vec<LaneId>,
        /// The projects.
        projects: Vec<ProjectId>,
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
            Self::Tasks { .. } | Self::BetweenTasksIn(_) | Self::WorkspaceAnd { .. } => false,
        }
    }

    /// Says if the selection has this grant. The objects must be grants.
    #[must_use]
    pub fn has_grant(&self, grant: &Grant) -> bool {
        match self {
            Self::All => true,
            Self::Only {
                actor,
                lanes,
                projects,
            } => {
                let has_scope = match grant.scope() {
                    Scope::Workspace => false,
                    Scope::Lane(lane) => lanes.contains(&lane),
                    Scope::Project(project) => projects.contains(&project),
                };

                has_scope || *actor == Some(grant.actor())
            }
            Self::Tasks { .. } | Self::BetweenTasksIn(_) | Self::WorkspaceAnd { .. } => false,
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
            | ObjectType::Project
            | ObjectType::Task
            | ObjectType::Relation
            | ObjectType::Comment
            | ObjectType::Question
            | ObjectType::Artifact => self.permits(Level::Read, Scope::Lane(lane)),
        }
    }

    /// The project of a task, as an actor with this access sees it. A project
    /// that the actor cannot read looks like no project.
    ///
    /// `docs/design/access.md` gives the rule, in "Hidden projects of a task".
    #[must_use]
    pub fn visible_project(&self, project: Option<ProjectId>) -> Option<ProjectId> {
        project.filter(|project| self.permits(Level::Read, Scope::Project(*project)))
    }

    /// The objects of a type whose events the actor `reader` can read, if it has
    /// this access.
    ///
    /// `docs/design/access.md` gives the rules, in "Who can read and create
    /// other objects".
    #[must_use]
    pub fn readable(&self, object: ObjectType, reader: ActorId, scopes: &Scopes) -> Readable {
        let is_admin = self.permits(Level::Admin, Scope::Workspace);
        let lanes_with = |level| {
            scopes
                .lanes
                .iter()
                .copied()
                .filter(|lane| self.permits(level, Scope::Lane(*lane)))
                .collect()
        };
        let projects_with = |level| {
            scopes
                .projects
                .iter()
                .copied()
                .filter(|project| self.permits(level, Scope::Project(*project)))
                .collect()
        };

        match object {
            ObjectType::Workspace => Readable::All,
            ObjectType::Label => Readable::WorkspaceAnd {
                lanes: lanes_with(Level::Read),
            },
            // `submit` shows a part of a lane, but its events have all of it.
            // A comment or a question belongs to the lane of its task.
            ObjectType::Lane | ObjectType::Status | ObjectType::Comment | ObjectType::Question => {
                Readable::Only {
                    actor: None,
                    lanes: lanes_with(Level::Read),
                    projects: Vec::new(),
                }
            }
            ObjectType::Task => Readable::Tasks {
                lanes: lanes_with(Level::Read),
                projects: projects_with(Level::Read),
            },
            ObjectType::Project => Readable::Only {
                actor: None,
                lanes: Vec::new(),
                projects: projects_with(Level::Read),
            },
            // An artifact belongs to a project, or to the lane of its task.
            ObjectType::Artifact => Readable::Only {
                actor: None,
                lanes: lanes_with(Level::Read),
                projects: projects_with(Level::Read),
            },
            ObjectType::Relation => Readable::BetweenTasksIn(lanes_with(Level::Read)),
            ObjectType::Actor | ObjectType::Token | ObjectType::Grant if is_admin => Readable::All,
            // Each actor knows the names of the others, but not their events.
            ObjectType::Actor | ObjectType::Token => Readable::Only {
                actor: Some(reader),
                lanes: Vec::new(),
                projects: Vec::new(),
            },
            ObjectType::Grant => Readable::Only {
                actor: Some(reader),
                lanes: lanes_with(Level::Admin),
                projects: projects_with(Level::Admin),
            },
        }
    }
}
