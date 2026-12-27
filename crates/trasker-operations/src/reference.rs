use std::fmt;

use trasker_domain::{
    ActorId, CommentId, LaneId, Name, ProjectId, TaskId, TextError,
    access::{FormatError, Handle},
    flow::{LaneKey, LaneKeyError},
    work::{TaskKey, TaskKeyError},
};
use uuid::Uuid;

use crate::fields::Problem;

/// How a request names an object: with its permanent identifier, or with its
/// visible name.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "each name is the kind of the name")]
pub enum Reference<I, N> {
    Id(I),
    Name(N),
}

/// Names a lane.
pub type LaneReference = Reference<LaneId, LaneKey>;

/// Names a task.
pub type TaskReference = Reference<TaskId, TaskKey>;

/// Names a project.
pub type ProjectReference = Reference<ProjectId, Name>;

/// Names a question. The key of its task is sufficient if the task has exactly
/// one open question to or from the caller.
pub type QuestionReference = Reference<CommentId, TaskKey>;

/// Names an actor.
pub type ActorReference = Reference<ActorId, Handle>;

impl LaneReference {
    /// Reads the key or the identifier of a lane.
    pub(crate) fn of_lane(text: String) -> Result<Self, LaneKeyError> {
        Self::parse(text, LaneId::new, LaneKey::new)
    }
}

impl TaskReference {
    /// Reads the key or the identifier of a task.
    pub(crate) fn of_task(text: String) -> Result<Self, TaskKeyError> {
        Self::parse(text, TaskId::new, |key| TaskKey::parse(&key))
    }
}

impl ProjectReference {
    /// Reads the name or the identifier of a project.
    pub(crate) fn of_project(text: String) -> Result<Self, TextError> {
        Self::parse(text, ProjectId::new, Name::new)
    }
}

impl QuestionReference {
    /// Reads the identifier of a question or the key of its task.
    pub(crate) fn of_question(text: String) -> Result<Self, Problem> {
        Self::parse(text, CommentId::new, |key| {
            TaskKey::parse(&key).map_err(|_| {
                Problem::new("must be the identifier of a question, or the key of its task")
            })
        })
    }
}

impl ActorReference {
    /// Reads the handle or the identifier of an actor.
    pub(crate) fn of_actor(text: String) -> Result<Self, FormatError> {
        Self::parse(text, ActorId::new, Handle::new)
    }
}

impl<I, N> Reference<I, N> {
    /// Reads a value in the form of a UUID always as an identifier.
    pub(crate) fn parse<E>(
        text: String,
        id: impl FnOnce(Uuid) -> I,
        name: impl FnOnce(String) -> Result<N, E>,
    ) -> Result<Self, E> {
        match Uuid::try_parse(&text) {
            Ok(uuid) => Ok(Self::Id(id(uuid))),
            Err(_) => name(text).map(Self::Name),
        }
    }
}

impl<I: fmt::Display, N: fmt::Display> fmt::Display for Reference<I, N> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Id(id) => id.fmt(formatter),
            Self::Name(name) => name.fmt(formatter),
        }
    }
}
