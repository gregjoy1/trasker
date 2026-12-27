//! The filters that `task list` and `task next` share.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Map;
use trasker_domain::{
    LabelId, LaneId, Name, StatusId, TaskId,
    access::{Level, Scope},
    flow::{Status, StatusChoice, StatusType},
    work::{
        Label, LabelChoice, LabelError, MetadataKey, MetadataValue, Obstacles, StatusUnknown, Task,
        TaskFacts, TaskFilter,
    },
};

use super::{
    label::{label_choices, label_error, visible_labels},
    sub_tasks::stored_parent,
    task::status_unknown,
};
use crate::{
    OperationError, Reference, TaskReference,
    caller::Caller,
    fields::{Fields, Problem},
    flow::requested_type,
    metadata::value_from_json,
    page::ListIdentity,
    store::{Reader, StoreError},
    stored_name::StoredName,
};

/// The checked form of [`trasker_protocol::TaskFilter`].
#[derive(Clone, Debug, Default)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct RequestedFilter {
    /// Never a type.
    pub statuses: Vec<StatusChoice>,
    pub status_types: Vec<StatusType>,
    pub parents: Vec<TaskReference>,
    pub below: Vec<TaskReference>,
    pub labels: Vec<LabelChoice>,
    pub without_labels: Vec<LabelChoice>,
    pub metadata: BTreeMap<MetadataKey, Vec<MetadataValue>>,
}

impl RequestedFilter {
    pub(super) fn from_fields(fields: &mut Fields) -> Option<Self> {
        let statuses = fields.list("status", |text| {
            Reference::parse(text, StatusId::new, Name::new)
        });
        let status_types = fields.some_of("status_type");
        let parents = fields.list("parent", TaskReference::of_task);
        let below = fields.list("below", TaskReference::of_task);
        let labels = label_choices(fields, "label");
        let without_labels = label_choices(fields, "without_label");
        let texts = fields.list("metadata", |entry| {
            metadata_entry(&entry, |text| {
                MetadataValue::text(text.to_owned()).map_err(Problem::from)
            })
        });
        let values = fields.list("metadata_json", |entry| {
            metadata_entry(&entry, |json| {
                let value = serde_json::from_str(json)
                    .map_err(|_| Problem::new("needs a value in JSON after the ="))?;

                value_from_json(value)
            })
        });
        let mut metadata = BTreeMap::<_, Vec<_>>::new();

        for (key, value) in [texts?, values?].into_iter().flatten() {
            metadata.entry(key).or_default().push(value);
        }

        Some(Self {
            statuses: statuses?
                .into_iter()
                .map(|status| match status {
                    Reference::Id(id) => StatusChoice::Id(id),
                    Reference::Name(name) => StatusChoice::Name(name),
                })
                .collect(),
            status_types: status_types?.into_iter().map(requested_type).collect(),
            parents: parents?,
            below: below?,
            labels: labels?,
            without_labels: without_labels?,
            metadata,
        })
    }

    /// Says if the caller selects the statuses itself. The usual statuses of the
    /// operation then have no effect.
    pub(super) fn selects_statuses(&self) -> bool {
        !(self.statuses.is_empty() && self.status_types.is_empty())
    }

    /// Finds the objects that the filter names, and records each used filter.
    /// `readable_lanes` has all lanes that the caller can read, so an object that
    /// it cannot read gets the error of a missing one.
    pub(super) fn find(
        self,
        reader: &dyn Reader,
        caller: &Caller,
        readable_lanes: &[LaneId],
        used: &mut UsedFilters,
    ) -> Result<TaskFilter, OperationError> {
        let Self {
            statuses,
            status_types,
            parents,
            below,
            labels,
            without_labels,
            metadata,
        } = self;
        let parents = find_tasks(reader, caller, &parents)?;
        let ancestors = find_tasks(reader, caller, &below)?;
        let labels_of_caller = if labels.is_empty() && without_labels.is_empty() {
            Vec::new()
        } else {
            visible_labels(reader, caller)?
        };

        // A name can mean more objects later, such as in a new lane. The cursor
        // then stays correct, because it has the name.
        used.add("status", statuses.iter().map(status_name));
        used.add(
            "status_type",
            status_types.iter().map(|named| named.stored_name()),
        );
        used.add("parent", &parents);
        used.add("below", &ancestors);
        used.add("label", labels.iter().map(label_name));
        used.add("without_label", without_labels.iter().map(label_name));
        used.add(
            "metadata",
            metadata.iter().flat_map(|(key, values)| {
                values
                    .iter()
                    .map(move |value| format!("{key}={}", crate::metadata::value_to_json(value)))
            }),
        );

        Ok(TaskFilter {
            statuses: find_statuses(reader, &statuses, readable_lanes)?,
            status_types,
            parents,
            ancestors,
            labels: labels
                .iter()
                .map(|label| find_labels(label, &labels_of_caller))
                .collect::<Result<_, _>>()?,
            without_labels: without_labels
                .iter()
                .map(|label| find_labels(label, &labels_of_caller))
                .collect::<Result<Vec<_>, _>>()?
                .concat(),
            metadata,
            ..TaskFilter::default()
        })
    }
}

/// Reads an entry such as `ci.version=1.10`. A key cannot contain `=`.
fn metadata_entry(
    entry: &str,
    read_value: impl FnOnce(&str) -> Result<MetadataValue, Problem>,
) -> Result<(MetadataKey, MetadataValue), Problem> {
    let (key, value) = entry
        .split_once('=')
        .ok_or_else(|| Problem::new("needs a key, then =, then the value"))?;

    Ok((MetadataKey::new(key)?, read_value(value)?))
}

fn status_name(choice: &StatusChoice) -> String {
    match choice {
        StatusChoice::Id(id) => id.to_string(),
        StatusChoice::Name(name) => name.without_case(),
        StatusChoice::Type(status_type) => status_type.stored_name().to_owned(),
    }
}

fn label_name(choice: &LabelChoice) -> String {
    match choice {
        LabelChoice::Id(id) => id.to_string(),
        LabelChoice::Name(name) => name.without_case(),
    }
}

/// Finds the tasks that a filter names. The caller must be able to read them.
fn find_tasks(
    reader: &dyn Reader,
    caller: &Caller,
    references: &[TaskReference],
) -> Result<Vec<TaskId>, OperationError> {
    references
        .iter()
        .map(|reference| Ok(caller.readable_task(reader, reference)?.task.id()))
        .collect()
}

/// Many lanes can have a status with the same name, and the filter selects all of
/// them. A name without a status is a mistake, and not an empty list.
fn find_statuses(
    reader: &dyn Reader,
    choices: &[StatusChoice],
    readable_lanes: &[LaneId],
) -> Result<Vec<StatusId>, OperationError> {
    if choices.is_empty() {
        return Ok(Vec::new());
    }

    let lanes = readable_lanes
        .iter()
        .map(|lane| reader.lane_statuses(*lane))
        .collect::<Result<Vec<_>, _>>()?;
    let mut found = BTreeSet::new();

    for choice in choices {
        let statuses: Vec<_> = lanes
            .iter()
            .filter_map(|statuses| choice.find(statuses))
            .map(Status::id)
            .collect();

        if statuses.is_empty() {
            return Err(status_unknown(StatusUnknown(Some(choice.clone()))));
        }

        found.extend(statuses);
    }

    Ok(Vec::from_iter(found))
}

/// The labels with this name: that of the workspace, or one of each lane. An
/// archived label is still on its tasks.
fn find_labels(choice: &LabelChoice, labels: &[Label]) -> Result<Vec<LabelId>, OperationError> {
    let found: Vec<_> = labels
        .iter()
        .filter(|label| choice.names(label))
        .map(Label::id)
        .collect();

    if found.is_empty() {
        return Err(label_error(LabelError::Unknown(choice.clone())));
    }

    Ok(found)
}

/// Loads what a filter needs to know about one task.
pub(super) fn task_facts(
    reader: &dyn Reader,
    caller: &Caller,
    filter: &TaskFilter,
    task: &Task,
) -> Result<TaskFacts, StoreError> {
    Ok(TaskFacts {
        obstacles: obstacles(reader, task)?,
        ancestors: if filter.ancestors.is_empty() {
            Vec::new()
        } else {
            known_ancestors(reader, caller, task)?
        },
    })
}

pub(super) fn obstacles(reader: &dyn Reader, task: &Task) -> Result<Obstacles, StoreError> {
    Ok(Obstacles::new(
        &reader.blockers(task.id())?,
        &reader.open_sub_task_ids(task.id())?,
    ))
}

/// Follows the parents of a task, but stops at a link between two tasks that the
/// caller cannot read.
fn known_ancestors(
    reader: &dyn Reader,
    caller: &Caller,
    task: &Task,
) -> Result<Vec<TaskId>, StoreError> {
    let is_readable = |task: &Task| caller.access.permits(Level::Read, Scope::Lane(task.lane()));
    let mut ancestors = Vec::new();
    let mut current = task.clone();

    while let Some(parent) = current.parent() {
        let parent = stored_parent(reader, parent)?;

        if !(is_readable(&current) || is_readable(&parent)) {
            break;
        }

        ancestors.push(parent.id());
        current = parent;
    }

    Ok(ancestors)
}

/// The filters and the order that a caller used, for a cursor. An unused filter is
/// not in it, so a new filter does not change the cursors of a list without it.
#[derive(Debug, Default)]
pub(super) struct UsedFilters(Map<String, serde_json::Value>);

impl UsedFilters {
    /// Records the values of a filter. Their order has no effect.
    pub(super) fn add<T: ToString>(&mut self, name: &str, values: impl IntoIterator<Item = T>) {
        let values: BTreeSet<_> = values.into_iter().map(|value| value.to_string()).collect();

        if !values.is_empty() {
            self.0.insert(name.to_owned(), values.into_iter().collect());
        }
    }

    pub(super) fn identity(self, caller: &Caller) -> ListIdentity {
        ListIdentity::new(caller.operation, &self.0.into())
    }
}
