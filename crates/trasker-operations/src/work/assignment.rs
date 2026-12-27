use trasker_domain::{
    access::Access,
    work::{AssignError, ReleaseReason, TakeError},
};
use trasker_protocol::{self as protocol, TaskOrKey};

use super::{
    holder::{ExpectedHolder, TaskHolder, holder_refused},
    task::task_reference,
};
use crate::{
    ActorReference, Answer, Context, OperationError, Sender, TaskReference,
    access::find_actor,
    fields::{Fields, FromFields},
    store::Change,
};

/// The checked form of [`protocol::TakeTask`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct TakeTask {
    pub task: TaskReference,
}

impl FromFields for TakeTask {
    type Call = protocol::TakeTask;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            task: task_reference(fields)?,
        })
    }
}

/// Starts a hold of the caller and its session.
pub fn take_task(context: Context<'_>, sender: &Sender, request: TakeTask) -> Answer<TaskOrKey> {
    context.command(sender, request, |reader, caller, request| {
        let (saved, permit) = caller.task(reader, &request.task)?;
        let task = &saved.task;
        let holder = || TaskHolder::load(reader, task, caller.now).map(Box::new);
        let taken = match task.take(caller.actor(), caller.session().cloned(), caller.now) {
            Ok(taken) => taken,
            Err(TakeError::Closed) => return Err(OperationError::TaskClosed(task.key().clone())),
            Err(TakeError::Held) => return Err(OperationError::TaskHeld(holder()?)),
            Err(TakeError::Reserved) => return Err(OperationError::TaskReserved(holder()?)),
        };

        let mut changes = permit.changes();

        changes.add(context.ids, Change::Task(taken));

        Ok((changes, task.id()))
    })
}

/// The checked form of [`protocol::ReleaseTask`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ReleaseTask {
    pub task: TaskReference,
    pub expected: ExpectedHolder,
    pub reason: Option<ReleaseReason>,
}

impl FromFields for ReleaseTask {
    type Call = protocol::ReleaseTask;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let task = task_reference(fields);
        let expected = ExpectedHolder::from_fields(fields);
        let reason = fields.optional("reason", ReleaseReason::new);

        Some(Self {
            task: task?,
            expected: expected?,
            reason: reason?,
        })
    }
}

/// Removes the assignee of a task, and its hold if there is one.
pub fn release_task(
    context: Context<'_>,
    sender: &Sender,
    request: ReleaseTask,
) -> Answer<TaskOrKey> {
    context.command(sender, request, |reader, caller, request| {
        let (saved, permit) = caller.task(reader, &request.task)?;
        let task = &saved.task;
        let check = request.expected.check(reader, caller)?;
        let released = task
            .release(&check, request.reason, caller.now)
            .map_err(|error| holder_refused(reader, caller, task, error))?;

        let mut changes = permit.changes();

        changes.add(context.ids, Change::Task(released));

        Ok((changes, task.id()))
    })
}

/// The checked form of [`protocol::AssignTask`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct AssignTask {
    pub task: TaskReference,
    pub assignee: ActorReference,
    pub expected: ExpectedHolder,
}

impl FromFields for AssignTask {
    type Call = protocol::AssignTask;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let task = task_reference(fields);
        let assignee = fields.required("assignee", ActorReference::of_actor);
        let expected = ExpectedHolder::from_fields(fields);

        Some(Self {
            task: task?,
            assignee: assignee?,
            expected: expected?,
        })
    }
}

/// Reserves a task for one actor.
pub fn assign_task(
    context: Context<'_>,
    sender: &Sender,
    request: AssignTask,
) -> Answer<TaskOrKey> {
    context.command(sender, request, |reader, caller, request| {
        let (saved, permit) = caller.task(reader, &request.task)?;
        let task = &saved.task;
        let check = request.expected.check(reader, caller)?;
        let actor = find_actor(reader, &request.assignee)?;
        let actor_access = Access::new(reader.grants(actor.id())?);
        let assigned = match task.assign(&check, &actor, &actor_access, caller.now) {
            Ok(assigned) => assigned,
            Err(AssignError::Holder(error)) => {
                return Err(holder_refused(reader, caller, task, error));
            }
            Err(AssignError::Closed) => return Err(OperationError::TaskClosed(task.key().clone())),
            Err(AssignError::ActorLacksAccess) => {
                return Err(OperationError::ActorLacksAccess {
                    actor: actor.id(),
                    handle: actor.handle().clone(),
                    lane: task.key().lane().clone(),
                });
            }
        };

        let mut changes = permit.changes();

        changes.add(context.ids, Change::Task(assigned));

        Ok((changes, task.id()))
    })
}
