//! The form of the events in the API. It is separate from the stored form.
#![warn(clippy::wildcard_enum_match_arm)]

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use trasker_domain::{
    ActorId, CommentId, LabelId, LaneId, ProjectId, StatusId, TaskId, Timestamp,
    access::{Access, Grant, Scope},
    collaboration::{Artifact, ArtifactParent, Comment, QuestionState},
    events::{
        AssignmentChange, CommentEdited, Event, EventData, LabelUpdated, LaneUpdated, ObjectType,
        ProjectUpdated, QuestionAnswered, Replaced, StatusUpdated, TaskLaneChanged, TaskUpdated,
    },
    flow::{Status, StatusType},
    planning::Project,
    work::{Assignment, Hold, Relation, Task},
};
use trasker_protocol::{
    self as protocol, Change, EVENT_FORMAT_VERSION, EventLane, HiddenValue, ObjectId,
};
use uuid::Uuid;

use super::format::{DEACTIVATED, REACTIVATED, subject_id};
use crate::{
    metadata,
    store::StoreError,
    stored_name::{StoredContent, StoredName},
    work::time_text,
};

type Changes = BTreeMap<String, Change>;

/// Writes an event for a caller with this access.
pub(super) fn reply(event: &Event, access: &Access) -> Result<protocol::Event, StoreError> {
    let Event {
        number,
        id,
        occurred_at,
        cause,
        data,
    } = event;
    let object_type = data.event_type().object();
    let (token, token_kind) = cause.token.unzip();

    Ok(protocol::Event {
        format_version: EVENT_FORMAT_VERSION,
        number: number.get(),
        id: id.as_uuid(),
        occurred_at: time_text(*occurred_at)?,
        actor: object(cause.actor.as_uuid()),
        session: cause.session.as_ref().map(ToString::to_string),
        token: token.map(|token| object(token.as_uuid())),
        token_kind: token_kind.map(|kind| kind.stored_name().to_owned()),
        event_type: data.event_type().name().to_owned(),
        subject: object(subject_id(data.subject())),
        lanes: data
            .lanes()
            .into_iter()
            .map(|lane| {
                if access.shows_lane_in_event(object_type, lane) {
                    EventLane::Visible(object(lane.as_uuid()))
                } else {
                    EventLane::Hidden(HiddenValue::HIDDEN)
                }
            })
            .collect(),
        changes: changes(data, access)?,
        caused_by: cause.caused_by.map(|event| object(event.as_uuid())),
        request_id: cause.request_id.as_ref().map(ToString::to_string),
    })
}

/// Gives each field the name and the form that it has in the reply for its
/// object. A linked object has only its identifier here.
#[expect(
    clippy::too_many_lines,
    reason = "it has one part for each type of event"
)]
fn changes(data: &EventData, access: &Access) -> Result<Changes, StoreError> {
    let changes = match data {
        EventData::WorkspaceInitialized(workspace) => created([("name", text(workspace.name()))]),
        EventData::WorkspaceUpdated(change) => replaced([("name", both(&change.name, text))]),
        EventData::ActorCreated(actor) => created([
            ("handle", text(actor.handle())),
            ("display_name", text(actor.display_name())),
            ("kind", name(actor.kind())),
            ("origin", name(actor.origin())),
            ("state", name(actor.state())),
        ]),
        EventData::ActorUpdated(change) => {
            replaced([("display_name", both(&change.display_name, text))])
        }
        EventData::ActorDeactivated(_) => {
            replaced([("state", both(&DEACTIVATED, |state| name(*state)))])
        }
        EventData::ActorReactivated(_) => {
            replaced([("state", both(&REACTIVATED, |state| name(*state)))])
        }
        EventData::GrantGiven(grant) => created(self::grant(grant)),
        EventData::GrantRevoked(grant) => removed(self::grant(grant)),
        EventData::TokenCreated(token) => created([
            ("name", text(token.name())),
            ("actor", actor(token.actor())),
            ("kind", name(token.kind())),
            ("created_at", time(token.created_at())?),
            ("expires_at", optional_time(token.expires_at())?),
            ("revoked_at", optional_time(token.revoked_at())?),
        ]),
        EventData::TokenRevoked(change) => created([("revoked_at", time(change.revoked_at)?)]),
        EventData::LabelCreated(label) => created([
            ("name", text(label.name())),
            (
                "lane",
                optional(label.scope().lane().as_ref(), |id| lane(*id)),
            ),
            ("color", optional(label.color(), text)),
            ("description", optional(label.description(), text)),
        ]),
        EventData::LabelUpdated(change) => label_updated(change),
        EventData::LabelArchived(_)
        | EventData::LaneArchived(_)
        | EventData::StatusArchived(_)
        | EventData::ProjectArchived(_)
        | EventData::ArtifactArchived(_) => archiving(true),
        EventData::LabelRestored(_)
        | EventData::LaneRestored(_)
        | EventData::StatusRestored(_)
        | EventData::ProjectRestored(_)
        | EventData::ArtifactRestored(_) => archiving(false),
        EventData::LaneCreated(lane) => created([
            ("key", text(lane.key())),
            ("name", text(lane.name())),
            ("description", optional(lane.description(), text)),
            ("default_status", status(lane.default_status())),
        ]),
        EventData::LaneUpdated(change) => lane_updated(change),
        EventData::StatusCreated(status) => status_created(status),
        EventData::StatusUpdated(change) => status_updated(change),
        EventData::ProjectCreated(project) => project_created(project)?,
        EventData::ProjectUpdated(change) => project_updated(change)?,
        EventData::ProjectStatusChanged(change) => {
            replaced([("status", both(&change.status, |status| name(*status)))])
        }
        EventData::TaskCreated(task) => task_created(task, access)?,
        EventData::TaskUpdated(change) => updated(change)?,
        EventData::TaskParentChanged(change) => replaced([(
            "parent",
            both(&change.parent, |parent| {
                optional(parent.as_ref(), |id| task(*id))
            }),
        )]),
        EventData::TaskProjectChanged(change) => replaced([(
            "project",
            both(&change.project, |project| task_project(access, *project)),
        )]),
        EventData::TaskStatusChanged(change) => {
            replaced(new_status(&change.status, change.status_type))
        }
        EventData::TaskLaneChanged(change) => lane_changed(change, access),
        EventData::TaskBlocked(_) => blocked(true),
        EventData::TaskUnblocked(_) => blocked(false),
        EventData::TaskSubTasksClosed(_) => replaced([(
            "has_open_sub_tasks",
            Change {
                old: true.into(),
                new: false.into(),
            },
        )]),
        EventData::RelationAdded(change) => created(relation(&change.relation)?),
        EventData::RelationRemoved(change) => removed(relation(&change.relation)?),
        EventData::CommentAdded(change) => comment_added(&change.comment)?,
        EventData::CommentEdited(change) => comment_edited(change)?,
        EventData::CommentMentioned(change) => created([("actor", actor(change.actor))]),
        EventData::QuestionAsked(change) => question_asked(&change.question)?,
        EventData::QuestionReplied(change) => {
            replaced([("last_reply", both_comments(&change.last_reply))])
        }
        EventData::QuestionAnswered(change) => question_answered(change),
        EventData::QuestionWithdrawn(_) => replaced([("state", closing(QuestionState::Withdrawn))]),
        EventData::ArtifactAdded(change) => artifact_added(&change.artifact)?,
        EventData::TaskLabelsChanged(change) => {
            replaced([("labels", both(&change.labels, labels))])
        }
        EventData::TaskTaken(change) | EventData::TaskAssigned(change) => {
            replaced(assignment(change)?)
        }
        EventData::TaskReleased(change, reason) => {
            let reason = Change {
                old: Value::Null,
                new: optional(reason.as_ref(), text),
            };

            replaced(assignment(change)?.into_iter().chain([("reason", reason)]))
        }
        EventData::TaskMetadataChanged(change) => {
            let values = metadata::changes_to_json(&change.changes);

            replaced([("metadata", both(&values, |values| json!(values)))])
        }
    };

    Ok(changes)
}

fn status_created(status: &Status) -> Changes {
    created([
        ("lane", lane(status.lane())),
        ("name", text(status.name())),
        ("type", name(status.status_type())),
        ("position", status.position().into()),
        ("color", optional(status.color(), text)),
        ("description", optional(status.description(), text)),
    ])
}

fn project_created(project: &Project) -> Result<Changes, StoreError> {
    Ok(created([
        ("name", text(project.name())),
        ("description", optional(project.description(), text)),
        ("status", name(project.status())),
        ("target_at", optional_time(project.target_at())?),
    ]))
}

/// It has only the fields that changed.
fn project_updated(change: &ProjectUpdated) -> Result<Changes, StoreError> {
    let ProjectUpdated {
        project: _,
        name,
        description,
        target_at,
    } = change;
    let fields = [
        ("name", name.as_ref().map(|name| both(name, text))),
        ("description", description.as_ref().map(both_optional)),
        ("target_at", target_at.map(both_times).transpose()?),
    ];

    Ok(changed(fields))
}

fn task_created(task: &Task, access: &Access) -> Result<Changes, StoreError> {
    Ok(created([
        ("key", in_task_lane(access, task.lane(), text(task.key()))),
        ("title", text(task.title())),
        (
            "description",
            optional(task.description(), |value| text(&value.text)),
        ),
        (
            "description_origin",
            optional(task.description(), |value| name(value.origin)),
        ),
        ("lane", in_task_lane(access, task.lane(), lane(task.lane()))),
        ("status", status(task.status())),
        ("status_type", name(task.status_type())),
        (
            "parent",
            optional(task.parent().as_ref(), |id| self::task(*id)),
        ),
        ("project", task_project(access, task.project())),
        ("priority", name(task.priority())),
        ("labels", labels(task.labels())),
        ("due_at", optional_time(task.due_at())?),
        ("origin", name(task.origin())),
        ("external_ref", optional(task.external_ref(), text)),
        ("metadata", metadata::to_json(task.metadata()).into()),
        ("created_by", actor(task.created_by())),
        ("created_at", time(task.created_at())?),
    ]))
}

/// It has a status only if no `task.status_changed` comes for it.
fn lane_changed(change: &TaskLaneChanged, access: &Access) -> Changes {
    let status = change.status.map(|change| {
        let same_type = Replaced {
            old: change.status_type,
            new: change.status_type,
        };

        new_status(&change.status, same_type)
    });

    let Replaced { old, new } = change.lane;
    let lanes = Change {
        old: in_task_lane(access, old, lane(old)),
        new: in_task_lane(access, new, lane(new)),
    };
    let keys = Change {
        old: in_task_lane(access, old, text(&change.key.old)),
        new: in_task_lane(access, new, text(&change.key.new)),
    };

    replaced(
        [("lane", lanes), ("key", keys)]
            .into_iter()
            .chain(status.into_iter().flatten()),
    )
}

/// A value in the event of a task that shows the lane.
fn in_task_lane(access: &Access, lane: LaneId, value: Value) -> Value {
    if access.shows_lane_in_event(ObjectType::Task, lane) {
        value
    } else {
        json!(HiddenValue::HIDDEN)
    }
}

/// A project that the reader cannot read looks like no project. It is not a
/// `HiddenValue`, because that would say that there is one.
fn task_project(access: &Access, project: Option<ProjectId>) -> Value {
    optional(access.visible_project(project).as_ref(), |id| {
        linked(id.as_uuid())
    })
}

fn new_status(
    status: &Replaced<StatusId>,
    status_type: Replaced<StatusType>,
) -> [(&'static str, Change); 2] {
    [
        ("status", both(status, |id| self::status(*id))),
        ("status_type", both(&status_type, |value| name(*value))),
    ]
}

fn grant(grant: &Grant) -> [(&'static str, Value); 3] {
    [
        ("actor", actor(grant.actor())),
        ("level", name(grant.level())),
        ("scope", scope(grant.scope())),
    ]
}

fn blocked(is_blocked: bool) -> Changes {
    let change = Change {
        old: (!is_blocked).into(),
        new: is_blocked.into(),
    };

    replaced([("blocked", change)])
}

fn relation(relation: &Relation) -> Result<[(&'static str, Value); 4], StoreError> {
    Ok([
        ("type", name(relation.relation_type())),
        ("source", task(relation.source())),
        ("target", task(relation.target())),
        ("created_at", time(relation.created_at())?),
    ])
}

fn comment_added(comment: &Comment) -> Result<Changes, StoreError> {
    Ok(created([
        ("task", task(comment.task())),
        (
            "parent",
            optional(comment.parent().as_ref(), |id| linked(id.as_uuid())),
        ),
        ("body", text(comment.body())),
        ("author", actor(comment.author())),
        ("origin", name(comment.origin())),
        ("created_at", time(comment.created_at())?),
    ]))
}

fn question_asked(comment: &Comment) -> Result<Changes, StoreError> {
    let question = comment.question();
    let session = question.and_then(|question| question.session.as_ref());
    let mut changes = comment_added(comment)?;

    changes.extend(created([
        (
            "asked_actor",
            optional(question, |question| actor(question.asked)),
        ),
        ("session", optional(session, text)),
        ("state", optional(question, |question| name(question.state))),
    ]));

    Ok(changes)
}

/// A different answer does not change the state.
fn question_answered(change: &QuestionAnswered) -> Changes {
    let state = change
        .answer
        .old
        .is_none()
        .then(|| closing(QuestionState::Answered));

    changed([
        ("answer", Some(both_comments(&change.answer))),
        ("state", state),
    ])
}

/// The new state of an open question.
fn closing(state: QuestionState) -> Change {
    Change {
        old: name(QuestionState::Open),
        new: name(state),
    }
}

fn artifact_added(artifact: &Artifact) -> Result<Changes, StoreError> {
    let parent = match artifact.parent() {
        ArtifactParent::Task(id) => json!({"type": "task", "id": id.to_string()}),
        ArtifactParent::Comment { comment, .. } => {
            json!({"type": "comment", "id": comment.to_string()})
        }
        ArtifactParent::Project(id) => json!({"type": "project", "id": id.to_string()}),
    };
    let content = StoredContent::new(artifact.content());

    Ok(created([
        ("parent", parent),
        ("title", text(artifact.title())),
        ("uri", content.uri.into()),
        ("file_name", content.file_name.into()),
        ("media_type", content.media_type.into()),
        ("size", content.size.into()),
        ("content_hash", content.content_hash.into()),
        ("usage", name(artifact.usage())),
        ("kind", optional(artifact.kind(), text)),
        ("origin", name(artifact.origin())),
        (
            "replaces",
            optional(artifact.replaces().as_ref(), |id| linked(id.as_uuid())),
        ),
        ("created_by", actor(artifact.created_by())),
        ("created_at", time(artifact.created_at())?),
    ]))
}

fn comment_edited(change: &CommentEdited) -> Result<Changes, StoreError> {
    let edited_at = Change {
        old: optional_time(change.edited_at.old)?,
        new: optional_time(change.edited_at.new)?,
    };

    Ok(replaced([
        ("body", both(&change.body, text)),
        ("edited_at", edited_at),
    ]))
}

/// It has only the fields that changed.
fn label_updated(change: &LabelUpdated) -> Changes {
    let LabelUpdated {
        label: _,
        scope: _,
        name,
        color,
        description,
    } = change;
    let fields = [
        ("name", name.as_ref().map(|name| both(name, text))),
        ("color", color.as_ref().map(both_optional)),
        ("description", description.as_ref().map(both_optional)),
    ];

    changed(fields)
}

/// It has only the fields that changed.
fn lane_updated(change: &LaneUpdated) -> Changes {
    let LaneUpdated {
        lane: _,
        name,
        description,
        default_status,
    } = change;
    let fields = [
        ("name", name.as_ref().map(|name| both(name, text))),
        ("description", description.as_ref().map(both_optional)),
        (
            "default_status",
            default_status
                .as_ref()
                .map(|change| both(change, |id| status(*id))),
        ),
    ];

    changed(fields)
}

/// It has only the fields that changed.
fn status_updated(change: &StatusUpdated) -> Changes {
    let StatusUpdated {
        status: _,
        lane: _,
        name,
        color,
        description,
        position,
    } = change;
    let fields = [
        ("name", name.as_ref().map(|name| both(name, text))),
        ("color", color.as_ref().map(both_optional)),
        ("description", description.as_ref().map(both_optional)),
        (
            "position",
            position
                .as_ref()
                .map(|position| both(position, |position| (*position).into())),
        ),
    ];

    changed(fields)
}

fn archiving(is_archived: bool) -> Changes {
    replaced([(
        "archived",
        Change {
            old: (!is_archived).into(),
            new: is_archived.into(),
        },
    )])
}

/// It has only the fields that changed.
fn updated(change: &TaskUpdated) -> Result<Changes, StoreError> {
    let TaskUpdated {
        of: _,
        title,
        description,
        priority,
        due_at,
    } = change;
    let fields = [
        ("title", title.as_ref().map(|title| both(title, text))),
        (
            "description",
            description.as_ref().map(|description| {
                both(description, |description| {
                    optional(description.as_ref(), |value| text(&value.text))
                })
            }),
        ),
        (
            "description_origin",
            description.as_ref().map(|description| {
                both(description, |description| {
                    optional(description.as_ref(), |value| name(value.origin))
                })
            }),
        ),
        (
            "priority",
            priority
                .as_ref()
                .map(|priority| both(priority, |value| name(*value))),
        ),
        ("due_at", due_at.map(both_times).transpose()?),
    ];

    Ok(changed(fields))
}

fn assignment(change: &AssignmentChange) -> Result<[(&'static str, Change); 3], StoreError> {
    let assignment = &change.assignment;
    let hold = |value: &Option<Assignment>| value.as_ref().and_then(|value| value.hold.clone());
    let holds = Replaced {
        old: hold(&assignment.old),
        new: hold(&assignment.new),
    };
    let taken_at = |hold: &Option<Hold>| optional_time(hold.as_ref().map(|hold| hold.taken_at));

    Ok([
        (
            "assignee",
            both(assignment, |value| {
                optional(value.as_ref(), |value| actor(value.assignee))
            }),
        ),
        (
            "assignee_session",
            both(&holds, |hold| {
                let session = hold.as_ref().and_then(|hold| hold.session.as_ref());

                optional(session, text)
            }),
        ),
        (
            "taken_at",
            Change {
                old: taken_at(&holds.old)?,
                new: taken_at(&holds.new)?,
            },
        ),
    ])
}

/// Leaves out each field that did not change.
fn changed<const N: usize>(fields: [(&str, Option<Change>); N]) -> Changes {
    replaced(
        fields
            .into_iter()
            .filter_map(|(field, change)| Some((field, change?))),
    )
}

fn replaced<'a>(fields: impl IntoIterator<Item = (&'a str, Change)>) -> Changes {
    fields
        .into_iter()
        .map(|(field, change)| (field.to_owned(), change))
        .collect()
}

fn both<T>(values: &Replaced<T>, write: impl Fn(&T) -> Value) -> Change {
    Change {
        old: write(&values.old),
        new: write(&values.new),
    }
}

/// The same for texts that the object can be without.
fn both_optional(values: &Replaced<Option<impl ToString>>) -> Change {
    both(values, |value| optional(value.as_ref(), text))
}

/// The same for comments that the object can be without.
fn both_comments(values: &Replaced<Option<CommentId>>) -> Change {
    both(values, |comment| {
        optional(comment.as_ref(), |id| linked(id.as_uuid()))
    })
}

/// The same for times that the object can be without.
fn both_times(values: Replaced<Option<Timestamp>>) -> Result<Change, StoreError> {
    Ok(Change {
        old: optional_time(values.old)?,
        new: optional_time(values.new)?,
    })
}

/// The fields of a new object, which have no old values.
fn created<const N: usize>(fields: [(&str, Value); N]) -> Changes {
    fields
        .into_iter()
        .map(|(field, new)| {
            let old = Value::Null;

            (field.to_owned(), Change { old, new })
        })
        .collect()
}

/// The fields of an object that is gone or revoked, which have no new values.
fn removed<const N: usize>(fields: [(&str, Value); N]) -> Changes {
    created(fields)
        .into_iter()
        .map(|(field, Change { old, new })| (field, Change { old: new, new: old }))
        .collect()
}

fn object(id: Uuid) -> ObjectId {
    ObjectId { id }
}

fn linked(id: Uuid) -> Value {
    json!({"id": id.to_string()})
}

fn actor(id: ActorId) -> Value {
    linked(id.as_uuid())
}

fn lane(id: LaneId) -> Value {
    linked(id.as_uuid())
}

fn task(id: TaskId) -> Value {
    linked(id.as_uuid())
}

fn status(id: StatusId) -> Value {
    linked(id.as_uuid())
}

fn labels(ids: &BTreeSet<LabelId>) -> Value {
    ids.iter().map(|id| linked(id.as_uuid())).collect()
}

fn scope(scope: Scope) -> Value {
    match scope {
        Scope::Workspace => json!({"type": "workspace"}),
        Scope::Lane(id) => json!({"type": "lane", "id": id.to_string()}),
        Scope::Project(id) => json!({"type": "project", "id": id.to_string()}),
    }
}

fn text(value: &impl ToString) -> Value {
    value.to_string().into()
}

/// The stored names never change, so they are also safe in the API.
fn name(value: impl StoredName) -> Value {
    value.stored_name().into()
}

fn time(time: Timestamp) -> Result<Value, StoreError> {
    time_text(time).map(Value::from)
}

fn optional_time(value: Option<Timestamp>) -> Result<Value, StoreError> {
    value.map_or(Ok(Value::Null), time)
}

fn optional<T>(value: Option<&T>, write: impl FnOnce(&T) -> Value) -> Value {
    value.map_or(Value::Null, write)
}
