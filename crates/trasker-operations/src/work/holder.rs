use std::fmt;

use serde_json::{Value, json};
use trasker_domain::{
    ActorId, LaneId, Name, TaskId, Timestamp,
    access::{Actor, Handle, Level, Scope},
    work::{Assignment, Hold, HolderCheck, HolderCheckError, Task, TaskKey},
};
use trasker_protocol::{LinkedActor, length_to_text, time_from_text};

use super::task::time_text;
use crate::{
    ActorReference, DeniedScope, OperationError, Reference,
    caller::Caller,
    fields::{Fields, Problem},
    store::{Reader, StoreError},
};

/// Who has a task now, for a caller that expected something different.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskHolder {
    id: TaskId,
    key: TaskKey,
    assignment: Option<(Handle, Assignment)>,
    /// The start of the hold in the form of a reply.
    taken_at: Option<String>,
    /// The time of the refused command.
    now: Timestamp,
}

impl TaskHolder {
    pub(super) fn load(
        reader: &dyn Reader,
        task: &Task,
        now: Timestamp,
    ) -> Result<Self, StoreError> {
        let assignment = task
            .assignment()
            .map(|assignment| {
                let handle = handle_of(reader, assignment.assignee)?;

                Ok::<_, StoreError>((handle, assignment.clone()))
            })
            .transpose()?;

        Ok(Self {
            id: task.id(),
            key: task.key().clone(),
            assignment,
            taken_at: task.assignment().map(taken_at).transpose()?.flatten(),
            now,
        })
    }

    /// The key of the task.
    pub(crate) fn key(&self) -> &TaskKey {
        &self.key
    }

    /// The facts for programs, with the names of the fields of a task.
    pub(crate) fn details(&self) -> [(&'static str, Value); 4] {
        let assignment = self.assignment.as_ref();
        let session = assignment.and_then(|(_, assignment)| session_of(assignment));

        [
            (
                "task",
                json!({"id": self.id.as_uuid(), "key": self.key.to_string()}),
            ),
            (
                "assignee",
                assignment.map_or(Value::Null, |(handle, assignment)| {
                    json!({"id": assignment.assignee.as_uuid(), "handle": handle.as_str()})
                }),
            ),
            (
                "assignee_session",
                session.map_or(Value::Null, |session| session.as_str().into()),
            ),
            (
                "taken_at",
                self.taken_at.as_deref().map_or(Value::Null, Value::from),
            ),
        ]
    }
}

impl fmt::Display for TaskHolder {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let key = &self.key;
        let Some((handle, assignment)) = &self.assignment else {
            return write!(formatter, "{key} has no assignee");
        };
        let Some(Hold { session, taken_at }) = &assignment.hold else {
            return write!(formatter, "{key} is reserved for {handle}");
        };
        let length = length_to_text(*taken_at, self.now);

        write!(formatter, "{key} is held by {handle} for {length}")?;

        match session {
            Some(session) => write!(formatter, " in the session {session}"),
            None => formatter.write_str(" without a session name"),
        }
    }
}

/// The assignment of a task, for a reply.
pub(super) struct ReplyAssignment {
    pub(super) assignee: Option<LinkedActor>,
    pub(super) session: Option<String>,
    pub(super) taken_at: Option<String>,
}

impl ReplyAssignment {
    pub(super) fn new(assignment: Option<(&Handle, &Assignment)>) -> Result<Self, StoreError> {
        let Some((handle, assignment)) = assignment else {
            return Ok(Self {
                assignee: None,
                session: None,
                taken_at: None,
            });
        };

        Ok(Self {
            assignee: Some(LinkedActor {
                id: assignment.assignee.as_uuid(),
                handle: handle.to_string(),
            }),
            session: session_of(assignment).map(ToString::to_string),
            taken_at: taken_at(assignment)?,
        })
    }

    pub(super) fn load(reader: &dyn Reader, task: &Task) -> Result<Self, StoreError> {
        let Some(assignment) = task.assignment() else {
            return Self::new(None);
        };
        let handle = handle_of(reader, assignment.assignee)?;

        Self::new(Some((&handle, assignment)))
    }
}

fn handle_of(reader: &dyn Reader, actor: ActorId) -> Result<Handle, StoreError> {
    reader
        .actor(actor)?
        .map(|actor| actor.handle().clone())
        .ok_or_else(|| StoreError::Damaged("a task has no assignee".to_owned()))
}

fn session_of(assignment: &Assignment) -> Option<&Name> {
    assignment.hold.as_ref()?.session.as_ref()
}

fn taken_at(assignment: &Assignment) -> Result<Option<String>, StoreError> {
    assignment
        .hold
        .as_ref()
        .map(|hold| time_text(hold.taken_at))
        .transpose()
}

/// The checked form of [`trasker_protocol::ExpectedHolder`].
#[derive(Clone, Debug)]
pub struct ExpectedHolder {
    /// The actor that must do the task, if the task had one.
    pub assignee: Option<ActorReference>,
    /// The hold of this actor.
    pub hold: Option<Hold>,
}

impl ExpectedHolder {
    /// Reads the three fields. The assignee is always necessary, because a
    /// forgotten one would look like a task without an assignee.
    pub(super) fn from_fields(fields: &mut Fields) -> Option<Self> {
        const ASSIGNEE: &str = "expected_assignee";
        const SESSION: &str = "expected_assignee_session";
        const TAKEN_AT: &str = "expected_taken_at";

        let has_assignee = fields.has(ASSIGNEE);
        let assignee = fields.optional(ASSIGNEE, actor_reference);
        let session = fields.optional(SESSION, Name::new);
        let taken_at = fields.optional(TAKEN_AT, |text| time_from_text(&text));

        if !has_assignee {
            let problem = "is missing. Copy the assignee of the task, or null if it has none";

            fields.refuse(ASSIGNEE, Problem::new(problem));

            return None;
        }

        let (assignee, session, taken_at) = (assignee?, session?, taken_at?);

        if session.is_some() && taken_at.is_none() {
            fields.refuse(SESSION, Problem::new(format!("needs {TAKEN_AT} too")));

            return None;
        }

        if taken_at.is_some() && assignee.is_none() {
            fields.refuse(TAKEN_AT, Problem::new("cannot come without an assignee"));

            return None;
        }

        Some(Self {
            assignee,
            hold: taken_at.map(|taken_at| Hold { session, taken_at }),
        })
    }

    /// Joins the expected values with the caller, for the rules.
    pub(super) fn check<'a>(
        self,
        reader: &dyn Reader,
        caller: &'a Caller,
    ) -> Result<HolderCheck<'a>, OperationError> {
        let expected = match self.assignee {
            Some(assignee) => Some(Assignment {
                assignee: find_actor(reader, &assignee)?.id(),
                hold: self.hold,
            }),
            None => None,
        };

        Ok(HolderCheck {
            expected,
            caller: caller.actor(),
            access: &caller.access,
        })
    }
}

pub(super) fn actor_reference(text: String) -> Result<ActorReference, Problem> {
    Reference::parse(text, ActorId::new, Handle::new)
        .map_err(|error| Problem::new(error.to_string()))
}

/// Each actor with a token can know the handles, so an unknown one shows
/// nothing hidden.
pub(super) fn find_actor(
    reader: &dyn Reader,
    actor: &ActorReference,
) -> Result<Actor, OperationError> {
    let found = match actor {
        Reference::Id(id) => reader.actor(*id)?,
        Reference::Name(handle) => reader.actor_by_handle(handle)?,
    };

    found.ok_or_else(|| OperationError::NotFound {
        object: "actor",
        name: actor.to_string(),
    })
}

/// The error for a caller that cannot release or assign the task.
pub(super) fn holder_refused(
    reader: &dyn Reader,
    caller: &Caller,
    task: &Task,
    error: HolderCheckError,
) -> OperationError {
    match error {
        HolderCheckError::HolderChanged => match TaskHolder::load(reader, task, caller.now) {
            Ok(holder) => OperationError::HolderChanged(Box::new(holder)),
            Err(error) => error.into(),
        },
        HolderCheckError::NeedsAdmin => needs_admin(reader, task.lane()),
    }
}

fn needs_admin(reader: &dyn Reader, lane: LaneId) -> OperationError {
    match DeniedScope::load(reader, Scope::Lane(lane)) {
        Ok(scope) => OperationError::AccessDenied {
            level: Level::Admin,
            scope,
        },
        Err(error) => error.into(),
    }
}
