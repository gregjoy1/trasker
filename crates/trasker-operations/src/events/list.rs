#![warn(clippy::wildcard_enum_match_arm)]

use std::collections::BTreeSet;

use serde_json::Map;
use trasker_domain::{
    LaneId,
    access::{Level, Scope, Scopes},
    events::{Event, EventNumber, EventType, ObjectType},
    flow::{Lane, StatusType},
    planning::Project,
};
use trasker_protocol::{self as protocol, Page};
use uuid::Uuid;

use super::{SubjectReference, TypeFilter, reply::reply};
use crate::{
    Answer, Context, LaneReference, OperationError, PageRequest, Reference, Sender,
    caller::Caller,
    fields::{Fields, FromFields, Problem},
    page::ListIdentity,
    store::{EventGroup, EventSelection, Position, Reader, StoreError},
};

/// The checked form of [`protocol::ListEvents`].
#[derive(Clone, Debug, Default)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ListEvents {
    pub lanes: Vec<LaneReference>,
    pub types: Vec<TypeFilter>,
    pub subjects: Vec<SubjectReference>,
    pub position: Option<Position>,
    pub newest_first: bool,
    pub page: PageRequest,
}

impl FromFields for ListEvents {
    type Call = protocol::ListEvents;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let lanes = fields.list("lane", LaneReference::of_lane);
        let types = fields.list("type", |text| TypeFilter::parse(&text));
        let subjects = fields.list("subject", |text| SubjectReference::parse(&text));
        let position = fields.optional("position", |text| {
            Position::parse(&text).ok_or_else(|| {
                Problem::new("is not a position. Copy the full header Trasker-Position of a reply")
            })
        });
        let newest_first = fields.choice("newest_first");
        let page = PageRequest::from_fields(fields);

        Some(Self {
            lanes: lanes?,
            types: types?,
            subjects: subjects?,
            position: position?,
            newest_first: newest_first?,
            page: page?,
        })
    }
}

/// Lists the events that the caller can read, by number.
pub fn list_events(
    context: Context<'_>,
    sender: &Sender,
    request: ListEvents,
) -> Answer<Page<protocol::Event>> {
    context.query(sender, request, |reader, caller, request| {
        let ListEvents {
            lanes,
            types,
            subjects,
            position,
            newest_first,
            page,
        } = request;
        let readable = readable_groups(reader, caller)?;
        let filter = Filter {
            lanes: caller.named_lanes(reader, &lanes)?,
            types: types.into_iter().collect(),
            subjects: named_subjects(reader, caller, &readable, &subjects)?,
            start: match position {
                Some(position) => event_of(reader, position)?,
                None => EventNumber::START,
            },
            newest_first,
        };
        let list = filter.identity(caller);
        let last_number = page.after(&list)?.map(EventNumber::new);
        let (after, before) = if newest_first {
            (filter.start, last_number)
        } else {
            (last_number.unwrap_or(filter.start), None)
        };

        let events = reader.events(&EventSelection {
            groups: &filter.groups(readable),
            lanes: filter.lanes.as_deref(),
            subjects: filter.subjects.as_deref(),
            after,
            before,
            newest_first,
            limit: page.rows_to_load(),
        })?;

        let Page { items, next_cursor } = page.page(list, events, |event| event.number.get());
        let items: Result<_, StoreError> = items
            .iter()
            .map(|event| reply(event, &caller.access))
            .collect();

        Ok(Page {
            items: items?,
            next_cursor,
        })
    })
}

/// The newest events that the caller can read.
pub(super) fn newest_events(
    reader: &dyn Reader,
    caller: &Caller,
    limit: u32,
) -> Result<Vec<Event>, StoreError> {
    reader.events(&EventSelection {
        groups: &readable_groups(reader, caller)?,
        lanes: None,
        subjects: None,
        after: EventNumber::START,
        before: None,
        newest_first: true,
        limit,
    })
}

/// The filters of a request, with permanent identifiers.
struct Filter {
    lanes: Option<Vec<LaneId>>,
    /// Without one, all types match.
    types: BTreeSet<TypeFilter>,
    subjects: Option<Vec<Uuid>>,
    start: EventNumber,
    newest_first: bool,
}

impl Filter {
    /// Keeps the types that the caller asks for.
    fn groups(&self, readable: Vec<EventGroup>) -> Vec<EventGroup> {
        if self.types.is_empty() {
            return readable;
        }

        readable
            .into_iter()
            .map(|mut group| {
                group
                    .types
                    .retain(|event| self.types.iter().any(|filter| filter.selects(*event)));

                if group.object == ObjectType::Task
                    && !group.types.contains(&EventType::TaskStatusChanged)
                {
                    group.new_status_types = self.new_status_types();
                }

                group
            })
            .filter(|group| !group.types.is_empty() || !group.new_status_types.is_empty())
            .collect()
    }

    fn new_status_types(&self) -> Vec<StatusType> {
        self.types
            .iter()
            .filter_map(|filter| match filter {
                TypeFilter::NewStatus(status) => Some(*status),
                TypeFilter::Type(_) | TypeFilter::Group(_) => None,
            })
            .collect()
    }

    fn identity(&self, caller: &Caller) -> ListIdentity {
        let Self {
            lanes,
            types,
            subjects,
            start,
            newest_first,
        } = self;
        let mut filters = Map::new();

        if let Some(lanes) = lanes {
            let lanes = lanes.iter().map(ToString::to_string).collect();

            filters.insert("lane".to_owned(), lanes);
        }

        if !types.is_empty() {
            let types = types.iter().map(ToString::to_string).collect();

            filters.insert("type".to_owned(), types);
        }

        if let Some(subjects) = subjects {
            let subjects = subjects.iter().map(ToString::to_string).collect();

            filters.insert("subject".to_owned(), subjects);
        }

        if *start != EventNumber::START {
            filters.insert("position".to_owned(), start.get().into());
        }

        if *newest_first {
            filters.insert("newest_first".to_owned(), true.into());
        }

        ListIdentity::new(caller.operation, &filters.into())
    }
}

/// All types of events, with the objects that the caller can read.
fn readable_groups(reader: &dyn Reader, caller: &Caller) -> Result<Vec<EventGroup>, StoreError> {
    let scopes = Scopes {
        lanes: reader.lanes()?.iter().map(Lane::id).collect(),
        projects: reader.projects()?.iter().map(Project::id).collect(),
    };

    Ok(ObjectType::ALL
        .iter()
        .map(|object| EventGroup {
            object: *object,
            readable: caller.access.readable(*object, caller.actor(), &scopes),
            types: EventType::ALL
                .iter()
                .copied()
                .filter(|event| event.object() == *object)
                .collect(),
            new_status_types: Vec::new(),
        })
        .collect())
}

fn event_of(reader: &dyn Reader, position: Position) -> Result<EventNumber, OperationError> {
    if position.history != reader.position()?.history {
        return Err(OperationError::HistoryChanged);
    }

    Ok(position.event)
}

/// The identifiers of the objects that the filter names, or `None` without a
/// filter. The caller must be able to read the events of each one.
fn named_subjects(
    reader: &dyn Reader,
    caller: &Caller,
    readable: &[EventGroup],
    references: &[SubjectReference],
) -> Result<Option<Vec<Uuid>>, OperationError> {
    if references.is_empty() {
        return Ok(None);
    }

    let subjects: Result<BTreeSet<_>, _> = references
        .iter()
        .map(|reference| named_subject(reader, caller, readable, reference))
        .collect();

    Ok(Some(Vec::from_iter(subjects?)))
}

fn named_subject(
    reader: &dyn Reader,
    caller: &Caller,
    readable: &[EventGroup],
    reference: &SubjectReference,
) -> Result<Uuid, OperationError> {
    match reference {
        SubjectReference::Id(id) => {
            // An identifier does not show the type of its object. But each
            // object has an event of its creation, so an object without a
            // readable event is hidden or missing.
            let events = reader.events(&EventSelection {
                groups: readable,
                lanes: None,
                subjects: Some(&[*id]),
                after: EventNumber::START,
                before: None,
                newest_first: false,
                limit: 1,
            })?;

            if events.is_empty() {
                return Err(OperationError::NotFound {
                    object: "object",
                    name: id.to_string(),
                });
            }

            Ok(*id)
        }
        SubjectReference::Task(key) => {
            let (task, _permit) = caller.task(reader, &Reference::Name(key.clone()))?;

            Ok(task.task.id().as_uuid())
        }
        SubjectReference::Lane(key) => {
            let (lane, _permit) = caller.lane(reader, &Reference::Name(key.clone()))?;

            Ok(lane.id().as_uuid())
        }
        SubjectReference::Actor(handle) => {
            let actor =
                reader
                    .actor_by_handle(handle)?
                    .ok_or_else(|| OperationError::NotFound {
                        object: "actor",
                        name: handle.to_string(),
                    })?;

            let is_readable = readable.iter().any(|group| {
                group.object == ObjectType::Actor && group.readable.has_actor(actor.id())
            });

            if !is_readable {
                // Each actor knows the handles, so the refusal shows nothing.
                let _permit = caller.check_level(reader, Level::Admin, Scope::Workspace)?;
            }

            Ok(actor.id().as_uuid())
        }
    }
}
