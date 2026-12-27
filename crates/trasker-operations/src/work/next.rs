use std::fmt::Display;

use trasker_domain::{
    LaneId, TaskId,
    access::{Level, Scope},
    flow::{LaneKey, StatusType},
    work::TaskOrder,
};
use trasker_protocol::{self as protocol, TakenTask, TaskOrKey};

use super::filter::{RequestedFilter, UsedFilters, task_facts};
use crate::{
    Answer, Context, Credentials, LaneReference, Reference,
    caller::{Caller, Outcome},
    fields::{Fields, FromFields},
    reply::Reply,
    store::{Change, Reader, StoreError, TaskSelection},
};

/// The checked form of [`protocol::NextTask`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct NextTask {
    pub lanes: Vec<LaneReference>,
    pub filter: RequestedFilter,
}

impl FromFields for NextTask {
    type Call = protocol::NextTask;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let lanes = fields.list("lane", |text| {
            Reference::parse(text, LaneId::new, LaneKey::new)
        });
        let filter = RequestedFilter::from_fields(fields);

        Some(Self {
            lanes: lanes?,
            filter: filter?,
        })
    }
}

/// Takes the first task of the default list order that matches the filter and that
/// nothing stops. Without a status in the filter, the task must be planned.
///
/// The store selects the task, because all tasks are too many to load. The
/// domain then checks it.
pub fn next_task(
    context: Context<'_>,
    credentials: &Credentials,
    request: NextTask,
) -> Answer<TakenTask> {
    context.command_or_nothing(credentials, request, |reader, caller, request| {
        let lanes = match caller.named_lanes(reader, &request.lanes)? {
            Some(lanes) => lanes,
            None => caller.lanes_with(reader, Level::Work)?,
        };
        let readable_lanes = caller.readable_lanes(reader)?;
        let selects_statuses = request.filter.selects_statuses();
        let mut filter =
            request
                .filter
                .find(reader, caller, &readable_lanes, &mut UsedFilters::default())?;

        if !selects_statuses {
            filter.status_types = vec![StatusType::Todo];
        }

        let selected = reader.tasks(&TaskSelection {
            lanes: &lanes,
            filter: &filter,
            readable_lanes: &readable_lanes,
            free_for: Some(caller.actor()),
            order: TaskOrder::default(),
            after: None,
            limit: 1,
        })?;
        let Some(selected) = selected.first() else {
            return Ok(Outcome::Nothing(TakenTask { task: None }));
        };

        let disagreement = |reason: &dyn Display| {
            StoreError::Damaged(format!(
                "the query for the next task selected {}, but {reason}",
                selected.key
            ))
        };
        let task = reader
            .task(selected.id)?
            .ok_or_else(|| disagreement(&"it is missing"))?
            .task;
        let permit = caller
            .check(reader, Scope::Lane(task.lane()))
            .map_err(|error| disagreement(&error))?;
        let facts = task_facts(reader, caller, &filter, &task)?;
        let taken = task
            .take_next(
                &filter,
                &facts,
                caller.actor(),
                caller.session().cloned(),
                caller.now,
            )
            .map_err(|error| disagreement(&error))?;

        let mut changes = permit.changes();

        changes.add(context.ids, Change::Task(taken));

        Ok(Outcome::Object(changes, task.id()))
    })
}

/// A repeat can come after the caller lost its access, so it follows the rules
/// of the other task commands.
impl Reply for TakenTask {
    type Id = TaskId;

    const OBJECT: &'static str = TaskOrKey::OBJECT;

    fn read(reader: &dyn Reader, caller: &Caller, id: TaskId) -> Result<Option<Self>, StoreError> {
        let task = TaskOrKey::read(reader, caller, id)?;

        Ok(task.map(|task| Self { task: Some(task) }))
    }
}
