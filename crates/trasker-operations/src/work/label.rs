use serde_json::Map;
use trasker_domain::{
    Color, LabelId, LaneId, Name, Summary,
    access::{Guarded, Scope},
    flow::{Lane, LaneKey},
    work::{Label, LabelChoice, LabelError, LabelUpdate, NewLabel},
};
use trasker_protocol::{self as protocol, LinkedLabel, LinkedLane, Page};
use uuid::Uuid;

use crate::{
    Answer, Context, Credentials, LaneReference, OperationError, PageRequest, Reference,
    caller::Caller,
    fields::{Fields, FromFields, Mistakes, Problem},
    page::ListIdentity,
    reply::Reply,
    store::{Change, Reader, StoreError},
};

/// The checked form of [`protocol::CreateLabel`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct CreateLabel {
    pub name: Name,
    pub lane: Option<LaneReference>,
    pub color: Option<Color>,
    pub description: Option<Summary>,
}

impl FromFields for CreateLabel {
    type Call = protocol::CreateLabel;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let name = fields.required("name", Name::new);
        let lane = fields.optional("lane", |text| {
            Reference::parse(text, LaneId::new, LaneKey::new)
        });
        let color = fields.optional("color", Color::new);
        let description = fields.optional("description", Summary::new);

        Some(Self {
            name: name?,
            lane: lane?,
            color: color?,
            description: description?,
        })
    }
}

/// Makes a label for the workspace or for one lane.
pub fn create_label(
    context: Context<'_>,
    credentials: &Credentials,
    request: CreateLabel,
) -> Answer<protocol::Label> {
    context.command(credentials, request, |reader, caller, request| {
        let (scope, permit) = match &request.lane {
            Some(lane) => {
                let (lane, permit) = caller.lane(reader, lane)?;

                (Scope::Lane(lane.id()), permit)
            }
            None => (Scope::Workspace, caller.check(reader, Scope::Workspace)?),
        };

        let id = LabelId::new(context.ids.next());
        let new = NewLabel {
            id,
            scope,
            name: request.name,
            color: request.color,
            description: request.description,
        };
        let label = Label::create(new, &reader.labels()?)?;

        let mut changes = permit.changes();

        changes.add(context.ids, Change::Label(label));

        Ok((changes, id))
    })
}

/// The checked form of [`protocol::UpdateLabel`].
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct UpdateLabel {
    pub label: LabelId,
    pub values: LabelUpdate,
}

impl FromFields for UpdateLabel {
    type Call = protocol::UpdateLabel;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        fields.refuse_removal("name");

        let label = label_id(fields);
        let name = fields.optional("name", Name::new);
        let color = fields.edit("color", Color::new);
        let description = fields.edit("description", Summary::new);

        Some(Self {
            label: label?,
            values: LabelUpdate {
                name: name?,
                color: color?,
                description: description?,
            },
        })
    }
}

/// Changes the values of a label.
pub fn update_label(
    context: Context<'_>,
    credentials: &Credentials,
    request: UpdateLabel,
) -> Answer<protocol::Label> {
    context.command(credentials, request, |reader, caller, request| {
        let (label, permit) = caller.label(reader, request.label)?;
        let new_state = label.update(request.values, &reader.labels()?)?;

        let mut changes = permit.changes();

        changes.add(context.ids, Change::Label(new_state));

        Ok((changes, label.id()))
    })
}

/// The checked form of [`protocol::ArchiveLabel`].
#[derive(Clone, Copy, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ArchiveLabel {
    pub label: LabelId,
}

impl FromFields for ArchiveLabel {
    type Call = protocol::ArchiveLabel;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            label: label_id(fields)?,
        })
    }
}

/// Stops new uses of a label.
pub fn archive_label(
    context: Context<'_>,
    credentials: &Credentials,
    request: ArchiveLabel,
) -> Answer<protocol::Label> {
    context.command(credentials, request, |reader, caller, request| {
        let (label, permit) = caller.label(reader, request.label)?;
        let mut changes = permit.changes();

        changes.add(context.ids, Change::Label(label.archive()));

        Ok((changes, label.id()))
    })
}

/// The checked form of [`protocol::RestoreLabel`].
#[derive(Clone, Copy, Debug)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct RestoreLabel {
    pub label: LabelId,
}

impl FromFields for RestoreLabel {
    type Call = protocol::RestoreLabel;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        Some(Self {
            label: label_id(fields)?,
        })
    }
}

/// Permits new uses of an archived label again.
pub fn restore_label(
    context: Context<'_>,
    credentials: &Credentials,
    request: RestoreLabel,
) -> Answer<protocol::Label> {
    context.command(credentials, request, |reader, caller, request| {
        let (label, permit) = caller.label(reader, request.label)?;
        let mut changes = permit.changes();

        changes.add(context.ids, Change::Label(label.restore()));

        Ok((changes, label.id()))
    })
}

/// Reads the labels that a request gives to a task or takes from it.
pub(super) fn label_choices(fields: &mut Fields, field: &str) -> Option<Vec<LabelChoice>> {
    let labels = fields.list(field, |text| {
        Reference::parse(text, LabelId::new, Name::new)
    })?;

    Some(
        labels
            .into_iter()
            .map(|label| match label {
                Reference::Id(id) => LabelChoice::Id(id),
                Reference::Name(name) => LabelChoice::Name(name),
            })
            .collect(),
    )
}

/// The labels that the caller can give to a task. A caller with only `submit`
/// cannot read the labels of the lane, so they are unknown to it.
pub(super) fn visible_labels(
    reader: &dyn Reader,
    caller: &Caller,
) -> Result<Vec<Label>, StoreError> {
    let mut labels = reader.labels()?;

    labels.retain(|label| label.is_visible(&caller.access));

    Ok(labels)
}

pub(super) fn label_error(error: LabelError) -> OperationError {
    const OBJECT: &str = "label";

    match error {
        LabelError::Unknown(choice) => OperationError::NotFound {
            object: OBJECT,
            name: match choice {
                LabelChoice::Id(id) => id.to_string(),
                LabelChoice::Name(name) => name.to_string(),
            },
        },
        LabelError::Archived(name) => OperationError::Archived {
            object: OBJECT,
            name: name.to_string(),
        },
        LabelError::AddedAndRemoved(_) => {
            let problem = Problem::new("has a label that add_labels also has, so select one");

            Mistakes::one("remove_labels", problem).into()
        }
    }
}

/// The labels of a task in a reply, by name.
pub(super) fn linked_labels(mut labels: Vec<(LabelId, Name)>) -> Vec<LinkedLabel> {
    labels.sort_by_cached_key(|(id, name)| (name.without_case(), *id));

    labels
        .into_iter()
        .map(|(id, name)| LinkedLabel {
            id: id.as_uuid(),
            name: name.to_string(),
        })
        .collect()
}

/// Reads the label in the path of a request. A path cannot contain each name.
fn label_id(fields: &mut Fields) -> Option<LabelId> {
    fields.required("label", |text| {
        Uuid::try_parse(&text)
            .map(LabelId::new)
            .map_err(|_| Problem::new("must be the identifier of a label"))
    })
}

impl Reply for protocol::Label {
    type Id = LabelId;

    const OBJECT: &'static str = "label";

    fn read(reader: &dyn Reader, caller: &Caller, id: LabelId) -> Result<Option<Self>, StoreError> {
        match reader.label(id)? {
            Some(label) if label.is_visible(&caller.access) => {
                reply(&reader.lanes()?, &label).map(Some)
            }
            _ => Ok(None),
        }
    }
}

/// The checked form of [`protocol::ListLabels`].
#[derive(Clone, Debug, Default)]
#[expect(missing_docs, reason = "the request type describes the values")]
pub struct ListLabels {
    pub lanes: Vec<LaneReference>,
    pub name: Option<Name>,
    pub archived: bool,
    pub page: PageRequest,
}

impl FromFields for ListLabels {
    type Call = protocol::ListLabels;

    fn from_fields(fields: &mut Fields) -> Option<Self> {
        let lanes = fields.list("lane", |text| {
            Reference::parse(text, LaneId::new, LaneKey::new)
        });
        let name = fields.optional("name", Name::new);
        let archived = fields.choice("archived");
        let page = PageRequest::from_fields(fields);

        Some(Self {
            lanes: lanes?,
            name: name?,
            archived: archived?,
            page: page?,
        })
    }
}

/// Lists the labels that the caller can read, by name.
pub fn list_labels(
    context: Context<'_>,
    credentials: &Credentials,
    request: ListLabels,
) -> Answer<Page<protocol::Label>> {
    context.query(credentials, request, |reader, caller, request| {
        let ListLabels {
            lanes,
            name,
            archived,
            page,
        } = request;
        let named = caller.named_lanes(reader, &lanes)?;
        let list = identity(caller, named.as_deref(), name.as_ref(), archived);
        let after: Option<(String, Uuid)> = page.after(&list)?;

        // Access needs all labels, and a workspace has few of them.
        let mut labels = visible_labels(reader, caller)?;

        labels.retain(|label| {
            let is_in_lanes = named.as_ref().is_none_or(|lanes| {
                lanes
                    .iter()
                    .any(|lane| label.scope().covers(Scope::Lane(*lane)))
            });

            is_in_lanes
                && (archived || !label.is_archived())
                && name
                    .as_ref()
                    .is_none_or(|name| label.name().is_same_name(name))
                && after.as_ref().is_none_or(|after| place(label) > *after)
        });
        labels.sort_by_cached_key(place);

        let all_lanes = reader.lanes()?;
        let Page { items, next_cursor } = page.page(list, labels, place);
        let items: Result<_, StoreError> =
            items.iter().map(|label| reply(&all_lanes, label)).collect();

        Ok(Page {
            items: items?,
            next_cursor,
        })
    })
}

/// The sort values of a label. Two lanes can each have a label with one name.
fn place(label: &Label) -> (String, Uuid) {
    (label.name().without_case(), label.id().as_uuid())
}

fn identity(
    caller: &Caller,
    lanes: Option<&[LaneId]>,
    name: Option<&Name>,
    archived: bool,
) -> ListIdentity {
    let mut filters = Map::new();

    if let Some(lanes) = lanes {
        let lanes = lanes.iter().map(ToString::to_string).collect();

        filters.insert("lane".to_owned(), lanes);
    }

    if let Some(name) = name {
        filters.insert("name".to_owned(), name.without_case().into());
    }

    if archived {
        filters.insert("archived".to_owned(), true.into());
    }

    ListIdentity::new(caller.operation, &filters.into())
}

/// `lanes` has all lanes of the workspace.
fn reply(lanes: &[Lane], label: &Label) -> Result<protocol::Label, StoreError> {
    let lane = label
        .scope()
        .lane()
        .map(|id| {
            lanes
                .iter()
                .find(|lane| lane.id() == id)
                .map(|lane| LinkedLane {
                    id: id.as_uuid(),
                    key: lane.key().to_string(),
                })
                .ok_or_else(|| {
                    StoreError::Damaged(format!("the lane of the label {} is missing", label.id()))
                })
        })
        .transpose()?;

    Ok(protocol::Label {
        id: label.id().as_uuid(),
        name: label.name().to_string(),
        lane,
        color: label.color().map(ToString::to_string),
        description: label.description().map(ToString::to_string),
        archived: label.is_archived(),
    })
}
