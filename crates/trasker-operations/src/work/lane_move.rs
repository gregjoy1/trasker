use trasker_domain::{
    access::Access,
    events::EventNumber,
    flow::StatusChoice,
    work::{ChangedStatus, Label, LaneMove, SubTaskChoice, Task},
};
use trasker_protocol::{self as protocol, TaskOrKey};

use super::{
    sub_tasks::{check_cancel, status_facts},
    task::{status_choice, task_reference},
    task_change::{status_refused, sub_task_choice},
};
use crate::{
    Answer, Context, LaneReference, Sender, TaskReference,
    fields::{Fields, FromFields},
    store::{Change, Reader, StoreError},
};

/// The checked form of [`protocol::MoveTaskLane`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct MoveTaskLane {
    pub task: TaskReference,
    pub version: EventNumber,
    pub lane: LaneReference,
    pub status: Option<StatusChoice>,
    pub sub_tasks: SubTaskChoice,
}

impl FromFields for MoveTaskLane {
    type Call = protocol::MoveTaskLane;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let task = task_reference(fields);
        let version = fields.version();
        let lane = fields.required("lane", LaneReference::of_lane);
        let status = status_choice(fields);
        let sub_tasks = sub_task_choice(fields);

        Some(Self {
            task: task?,
            version: version?,
            lane: lane?,
            status: status?,
            sub_tasks: sub_tasks?,
        })
    }
}

/// Moves a task with its full history to a different lane. A caller that cannot
/// read the new lane gets only the new key.
pub fn move_task_lane(
    context: Context<'_>,
    sender: &Sender,
    request: MoveTaskLane,
) -> Answer<TaskOrKey> {
    context.command(sender, request, |reader, caller, request| {
        let (task, permit) = caller.task(reader, &request.task)?;
        let lane = caller.new_lane(reader, &request.lane)?;
        let is_new = lane.id() != task.task.lane();
        let to = LaneMove {
            statuses: reader.lane_statuses(lane.id())?,
            number: reader.next_task_number(lane.id())?,
            status: request.status,
            labels: labels_of(reader, &task.task)?,
            assignee: access_of_assignee(reader, &task.task)?,
            lane,
        };
        let open_sub_tasks = reader.open_sub_tasks(task.task.id())?;
        // The domain refuses a wrong status, and a move to the same lane changes
        // nothing. Both cancel nothing.
        let sub_tasks = match to.status_for(task.task.status_type()) {
            Ok(status) if is_new => request.sub_tasks.for_status_type(status.status_type()),
            Ok(_) | Err(_) => SubTaskChoice::Keep,
        };

        if sub_tasks == SubTaskChoice::Cancel {
            check_cancel(reader, caller, &task.task, &open_sub_tasks)?;
        }

        let facts = status_facts(reader, &task.task, &open_sub_tasks, sub_tasks)?;
        let ChangedStatus {
            canceled,
            task: moved,
        } = task
            .move_lane(request.version, &to, sub_tasks, facts, caller.now)
            .map_err(|error| status_refused(reader, caller, &task, &open_sub_tasks, error))?;

        let mut changes = permit.changes();

        for sub_task in canceled {
            changes.add(context.ids, Change::Task(sub_task));
        }

        changes.add(context.ids, Change::Task(moved));

        Ok((changes, task.task.id()))
    })
}

fn labels_of(reader: &dyn Reader, task: &Task) -> Result<Vec<Label>, StoreError> {
    task.labels()
        .iter()
        .map(|id| {
            reader
                .label(*id)?
                .ok_or_else(|| StoreError::Damaged(format!("a label of {} is missing", task.key())))
        })
        .collect()
}

fn access_of_assignee(reader: &dyn Reader, task: &Task) -> Result<Access, StoreError> {
    let grants = match task.assignment() {
        Some(assignment) => reader.grants(assignment.assignee)?,
        None => Vec::new(),
    };

    Ok(Access::new(grants))
}
