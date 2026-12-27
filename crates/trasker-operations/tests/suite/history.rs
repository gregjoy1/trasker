//! The state of all tasks from the events alone, and the rules that it obeys
//! after each event: `docs/design/testing.md`, "Parallel work".

#![warn(clippy::wildcard_enum_match_arm)]

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    fmt::Debug,
};

use trasker_domain::{
    ActorId, ArtifactId, CommentId, GrantId, LabelId, LaneId, Name, ProjectId, RelationId,
    StatusId, TaskId, Timestamp, TokenId,
    access::{Access, Actor, ActorState, Grant, Level, Origin, Scope, Token, Workspace},
    collaboration::{
        Artifact, ArtifactParent, Comment, LastReply, QuestionState, StoredArtifact, StoredComment,
    },
    events::{
        ArtifactAdded, ArtifactArchiving, AssignmentChange, CommentAdded, CommentEdited,
        CommentMentioned, Event, EventData, EventNumber, LabelUpdated, LaneUpdated, ProjectUpdated,
        QuestionAnswered, QuestionAsked, QuestionReplied, QuestionWithdrawn, Replaced,
        StatusUpdated, TaskLaneChanged, TaskMetadataChanged, TaskUpdated,
    },
    flow::{Lane, Status, StatusType, StoredLane, StoredStatus},
    planning::{Project, StoredProject},
    work::{
        Assignment, Label, Metadata, Obstacles, Relation, RelationType, ReleaseReason, SavedTask,
        StoredLabel, StoredTask, Task, TaskKey,
    },
};
use trasker_operations::store::{ArtifactSelection, CommentSelection, Reader, Store};

use crate::work_next::all_tasks;

/// What a command `next` can take.
pub(crate) struct Next {
    pub(crate) status_type: StatusType,
    /// The keys of the lanes. Without one, all lanes.
    pub(crate) lanes: Vec<String>,
}

/// Replays all events of a store. It checks the rules after each event, and at
/// the end the state of the store. `nexts` has the `request_id` of each command
/// `next`.
pub(crate) fn assert_events_explain(
    store: &dyn Store,
    nexts: &BTreeMap<String, Next>,
) -> Vec<Event> {
    let reader = store.reader().unwrap();
    let events = reader.events_after(EventNumber::START, u32::MAX).unwrap();
    let mut history = History::default();
    let mut rest = events.as_slice();

    while let [event, after @ ..] = rest {
        let is_effect = |event: &&Event| effect(event).is_some();
        let effects = after.iter().take_while(is_effect).count();
        let (effects, next) = after.split_at(effects);

        history.follow(event, effects, nexts);
        rest = next;
    }

    history.end_command();
    history.assert_is_state_of(&*reader);

    events
}

/// What a calculated event says about a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Effect {
    Blocked,
    Unblocked,
    SubTasksClosed,
    Released,
}

fn effect(event: &Event) -> Option<(Effect, TaskId)> {
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "`follow` refuses a new event that no one handles"
    )]
    match &event.data {
        EventData::TaskBlocked(of) => Some((Effect::Blocked, of.task)),
        EventData::TaskUnblocked(of) => Some((Effect::Unblocked, of.task)),
        EventData::TaskSubTasksClosed(of) => Some((Effect::SubTasksClosed, of.task)),
        // A caller causes the other releases.
        EventData::TaskReleased(change, _) if event.cause.caused_by.is_some() => {
            Some((Effect::Released, change.of.task))
        }
        _ => None,
    }
}

#[derive(Default)]
struct History {
    workspace: Option<Workspace>,
    tasks: BTreeMap<TaskId, StoredTask>,
    /// The tasks that moved, with each key that they had before.
    old_keys: BTreeMap<String, TaskId>,
    versions: BTreeMap<TaskId, EventNumber>,
    relations: BTreeMap<RelationId, Relation>,
    comments: BTreeMap<CommentId, StoredComment>,
    artifacts: BTreeMap<ArtifactId, StoredArtifact>,
    labels: BTreeMap<LabelId, StoredLabel>,
    projects: BTreeMap<ProjectId, StoredProject>,
    lanes: BTreeMap<LaneId, StoredLane>,
    statuses: BTreeMap<StatusId, StoredStatus>,
    /// The grants that no one revoked.
    grants: BTreeMap<GrantId, Grant>,
    /// The tokens that no one revoked.
    tokens: BTreeMap<TokenId, Token>,
    /// The display name of each actor.
    actors: BTreeMap<ActorId, Name>,
    handles: BTreeMap<String, ActorId>,
    /// The actors that cannot send commands.
    deactivated: BTreeSet<ActorId>,
    system: Option<ActorId>,
    /// The tasks that each task must have a `mentions` relation to.
    mentioned: BTreeMap<TaskId, BTreeSet<TaskId>>,
    /// The actors that a new text of this command mentions, and that did not get
    /// their event yet.
    awaited_mentions: BTreeSet<(CommentId, ActorId)>,
    /// The `request_id` of the command that the last event belongs to.
    command: Option<Name>,
    /// All commands that have events.
    commands: BTreeSet<String>,
}

impl History {
    fn follow(&mut self, event: &Event, effects: &[Event], nexts: &BTreeMap<String, Next>) {
        let command = event.cause.request_id.as_ref();

        if command.is_none() || command != self.command.as_ref() {
            self.end_command();
            self.command = command.cloned();

            if let Some(command) = command {
                let is_new = self.commands.insert(command.to_string());

                assert!(is_new, "the events of {command} are not together");
            }
        }

        assert!(
            !self.deactivated.contains(&event.cause.actor),
            "a deactivated actor caused {event:?}"
        );

        if let EventData::TaskTaken(change) = &event.data {
            self.assert_can_take(event, change, nexts);
        }

        let blocked = self.blocked();
        let parents = self.parents_of_open();

        self.apply(event);
        self.assert_rules(event);

        // The events that this one must cause.
        let new_blocked = self.blocked();
        let new_parents = self.parents_of_open();
        let with =
            |effect, tasks: BTreeSet<TaskId>| tasks.into_iter().map(move |task| (effect, task));
        let expected: Vec<_> = with(Effect::Blocked, &new_blocked - &blocked)
            .chain(with(Effect::Unblocked, &blocked - &new_blocked))
            .chain(with(Effect::SubTasksClosed, &parents - &new_parents))
            .chain(with(Effect::Released, self.tasks_to_release(event)))
            .collect();
        let mut found: Vec<_> = effects.iter().filter_map(effect).collect();

        found.sort_unstable();
        assert_eq!(found, expected, "the effects of {event:?}");

        for effect in effects {
            assert_eq!(effect.cause.caused_by, Some(event.id), "{effect:?}");
            assert_eq!(Some(effect.cause.actor), self.system, "{effect:?}");
            assert_eq!(effect.occurred_at, event.occurred_at, "{effect:?}");

            // The other effects change no value.
            if let EventData::TaskReleased(change, reason) = &effect.data {
                assert_eq!(change.assignment.new, None);
                assert_eq!(
                    reason.as_ref().map(ReleaseReason::as_str),
                    Some("assignee deactivated")
                );
                self.apply(effect);
            }
        }
    }

    /// The tasks that the tracker must release because of an event.
    fn tasks_to_release(&self, event: &Event) -> BTreeSet<TaskId> {
        let EventData::ActorDeactivated(actor) = event.data else {
            return BTreeSet::new();
        };
        let is_assigned = |task: &&StoredTask| {
            task.assignment
                .as_ref()
                .is_some_and(|assignment| assignment.assignee == actor)
        };

        self.tasks
            .values()
            .filter(is_assigned)
            .map(|task| task.id)
            .collect()
    }

    #[expect(
        clippy::too_many_lines,
        reason = "it has one part for each type of event"
    )]
    fn apply(&mut self, event: &Event) {
        let now = event.occurred_at;

        match &event.data {
            EventData::WorkspaceInitialized(workspace) => {
                self.workspace = Some(workspace.clone());
            }
            EventData::WorkspaceUpdated(change) => {
                let mut name = self.workspace.as_ref().unwrap().name().clone();

                replace(&mut name, &change.name);
                self.workspace = Some(Workspace::from_stored(change.workspace, name));
            }
            EventData::TokenCreated(token) => {
                let second = self.tokens.insert(token.id(), token.clone());

                assert_eq!(second, None, "a second {token:?}");
            }
            EventData::TokenRevoked(change) => {
                assert!(self.tokens.remove(&change.token).is_some());
                self.assert_admin_remains(now);
            }
            EventData::StatusCreated(status) => {
                self.statuses.insert(status.id(), stored_status(status));
            }
            EventData::StatusUpdated(change) => self.update_status(change),
            EventData::StatusArchived(change) => self.archive_status(change.status),
            EventData::StatusRestored(change) => {
                let status = self.statuses.get_mut(&change.status).unwrap();

                assert!(status.is_archived);
                status.is_archived = false;
            }
            EventData::LaneCreated(lane) => {
                self.lanes.insert(lane.id(), stored_lane(lane));
            }
            EventData::LaneUpdated(change) => self.update_lane(change),
            EventData::LaneArchived(lane) => self.archive_lane(*lane),
            EventData::LaneRestored(id) => {
                let lane = self.lanes.get_mut(id).unwrap();

                assert!(lane.is_archived);
                lane.is_archived = false;
            }
            EventData::ActorCreated(actor) => self.create_actor(actor),
            EventData::ActorUpdated(change) => {
                let name = self.actors.get_mut(&change.actor).unwrap();

                replace(name, &change.display_name);
            }
            EventData::ActorDeactivated(actor) => {
                assert!(self.deactivated.insert(*actor), "{actor} was not active");
                self.assert_admin_remains(now);
            }
            EventData::ActorReactivated(actor) => {
                assert!(self.deactivated.remove(actor), "{actor} was active");
            }
            EventData::GrantGiven(grant) => {
                let second = self.grants.insert(grant.id(), grant.clone());

                assert_eq!(second, None, "a second {grant:?}");
            }
            EventData::GrantRevoked(revoked) => {
                let given = self.grants.remove(&revoked.id()).unwrap();
                let values = |grant: &Grant| (grant.actor(), grant.level(), grant.scope());

                assert_eq!(values(&given), values(revoked));
                self.assert_admin_remains(now);
            }
            EventData::LabelCreated(label) => {
                self.labels.insert(label.id(), stored_label(label));
                self.assert_name_is_unique(label.id());
            }
            EventData::LabelUpdated(change) => self.update_label(change),
            EventData::LabelArchived(change) => {
                let label = self.labels.get_mut(&change.label).unwrap();

                assert!(!label.is_archived);
                label.is_archived = true;
            }
            EventData::LabelRestored(change) => {
                let label = self.labels.get_mut(&change.label).unwrap();

                assert!(label.is_archived);
                label.is_archived = false;
            }
            EventData::ProjectCreated(project) => {
                self.projects.insert(project.id(), stored_project(project));
                self.assert_project_name_is_unique(project.id());
            }
            EventData::ProjectUpdated(change) => self.update_project(change),
            EventData::ProjectStatusChanged(change) => {
                let project = self.projects.get_mut(&change.project).unwrap();

                replace(&mut project.status, &change.status);
            }
            EventData::ProjectArchived(id) => {
                let project = self.projects.get_mut(id).unwrap();

                assert!(!project.is_archived);
                project.is_archived = true;
            }
            EventData::ProjectRestored(id) => {
                let project = self.projects.get_mut(id).unwrap();

                assert!(project.is_archived);
                project.is_archived = false;
            }
            EventData::TaskCreated(task) => self.create(event, task),
            EventData::TaskUpdated(change) => self.update(change, now),
            EventData::TaskParentChanged(change) => {
                replace(
                    &mut self.changed(change.of.task, now).parent,
                    &change.parent,
                );
            }
            EventData::TaskProjectChanged(change) => {
                replace(
                    &mut self.changed(change.of.task, now).project,
                    &change.project,
                );
                self.assert_can_come_into(change.project.new);
            }
            EventData::TaskStatusChanged(change) => {
                let task = self.changed(change.of.task, now);

                replace(&mut task.status, &change.status);
                assert_eq!(task.status_type, change.status_type.old);
                task.status_type = change.status_type.new;
                self.assert_can_move_to(change.status.new, change.status_type.new);
            }
            EventData::TaskLaneChanged(change) => self.move_lane(change, now),
            EventData::TaskLabelsChanged(change) => {
                let Replaced { old, new } = &change.labels;

                replace(
                    &mut self.changed(change.of.task, now).labels,
                    &change.labels,
                );
                self.assert_can_get(change.of.lane, new - old);
            }
            EventData::TaskTaken(change)
            | EventData::TaskReleased(change, _)
            | EventData::TaskAssigned(change) => {
                let task = self.changed(change.of.task, now);

                replace(&mut task.assignment, &change.assignment);
            }
            EventData::TaskMetadataChanged(change) => self.set_metadata(change, now),
            EventData::RelationAdded(change) => self.relate(change.relation),
            EventData::CommentAdded(change) => self.comment(event, change),
            EventData::CommentEdited(change) => self.edit_comment(event, change),
            EventData::CommentMentioned(change) => self.mention_actor(event, *change),
            EventData::QuestionAsked(change) => self.ask(event, change),
            EventData::QuestionReplied(change) => self.reply_to_question(event, change),
            EventData::QuestionAnswered(change) => self.answer(event, change),
            EventData::QuestionWithdrawn(change) => self.withdraw(event, change),
            EventData::ArtifactAdded(change) => self.artifact(event, change),
            EventData::ArtifactArchived(change) => self.set_archived(*change, true),
            EventData::ArtifactRestored(change) => self.set_archived(*change, false),
            EventData::RelationRemoved(change) => {
                let removed = self.relations.remove(&change.relation.id());

                assert_eq!(removed, Some(change.relation));
            }
            EventData::TaskBlocked(_)
            | EventData::TaskUnblocked(_)
            | EventData::TaskSubTasksClosed(_) => {
                unreachable!("{event:?} does not come after its cause")
            }
        }

        if let Some(task) = event.data.versioned_task() {
            self.versions.insert(task, event.number);
        }
    }

    /// The task that a change belongs to, with its new time.
    fn changed(&mut self, task: TaskId, now: Timestamp) -> &mut StoredTask {
        let task = self.tasks.get_mut(&task).unwrap();

        assert!(
            !self.lanes[&task.lane].is_archived,
            "{} changes in an archived lane",
            task.key
        );

        task.updated_at = now;

        task
    }

    fn create(&mut self, event: &Event, task: &Task) {
        let is_unique = self.tasks.values().all(|other| {
            other.id != task.id()
                && other.key != *task.key()
                && (task.external_ref().is_none()
                    || other.external_ref.as_ref() != task.external_ref())
        });

        assert!(is_unique, "a second {task:?}");
        assert_eq!(task.created_by(), event.cause.actor);
        assert_eq!(task.created_at(), event.occurred_at);
        assert_eq!(task.assignment(), None);
        assert!(!self.lanes[&task.lane()].is_archived);
        self.assert_can_get(task.lane(), task.labels().clone());
        self.assert_can_come_into(task.project());
        self.assert_can_move_to(task.status(), task.status_type());
        self.tasks.insert(task.id(), stored_task(task));
        self.read_mentions(task.id(), None);
    }

    fn update(&mut self, change: &TaskUpdated, now: Timestamp) {
        let TaskUpdated {
            of,
            title,
            description,
            priority,
            due_at,
        } = change;
        let values = self.changed(of.task, now);

        assert_eq!(values.lane, of.lane);
        replace_if(&mut values.title, title.as_ref());
        replace_if(&mut values.description, description.as_ref());
        replace_if(&mut values.priority, priority.as_ref());
        replace_if(&mut values.due_at, due_at.as_ref());

        if description.is_some() {
            self.read_mentions(of.task, None);
        }
    }

    fn move_lane(&mut self, change: &TaskLaneChanged, now: Timestamp) {
        let TaskLaneChanged {
            task: id,
            lane,
            key,
            status,
        } = change;
        let is_new_key = self.tasks.values().all(|task| task.key != key.new)
            && !self.old_keys.contains_key(&key.new.to_string());
        let to = &self.lanes[&lane.new];

        assert!(is_new_key, "a second {}", key.new);
        assert!(!to.is_archived);
        assert_eq!(to.key, *key.new.lane());

        let task = self.changed(*id, now);

        replace(&mut task.lane, lane);
        replace(&mut task.key, key);

        if let Some(change) = status {
            assert_eq!(task.status_type, change.status_type);
            replace(&mut task.status, &change.status);
            self.assert_can_move_to(change.status.new, change.status_type);
        }

        self.old_keys.insert(key.old.to_string(), *id);
    }

    fn set_metadata(&mut self, change: &TaskMetadataChanged, now: Timestamp) {
        let task = self.changed(change.of.task, now);
        let mut values: BTreeMap<_, _> = task
            .metadata
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();

        for (key, change) in &change.changes {
            let mut value = values.remove(key);

            replace(&mut value, change);
            values.extend(value.map(|value| (key.clone(), value)));
        }

        task.metadata = Metadata::new(values).unwrap();
    }

    fn update_label(&mut self, change: &LabelUpdated) {
        let label = self.labels.get_mut(&change.label).unwrap();

        replace_if(&mut label.name, change.name.as_ref());
        replace_if(&mut label.color, change.color.as_ref());
        replace_if(&mut label.description, change.description.as_ref());
        self.assert_name_is_unique(change.label);
    }

    fn update_project(&mut self, change: &ProjectUpdated) {
        let project = self.projects.get_mut(&change.project).unwrap();

        replace_if(&mut project.name, change.name.as_ref());
        replace_if(&mut project.description, change.description.as_ref());
        replace_if(&mut project.target_at, change.target_at.as_ref());
        self.assert_project_name_is_unique(change.project);
    }

    fn assert_project_name_is_unique(&self, id: ProjectId) {
        let name = &self.projects[&id].name;
        let mut others = self.projects.values().filter(|other| other.id != id);

        assert!(
            !others.any(|other| other.name.is_same_name(name)),
            "a second {name}"
        );
    }

    fn create_actor(&mut self, actor: &Actor) {
        let second = self.actors.insert(actor.id(), actor.display_name().clone());

        assert_eq!(actor.state(), ActorState::Active);
        assert_eq!(second, None, "a second {actor:?}");

        self.handles.insert(actor.handle().to_string(), actor.id());

        if actor.handle().as_str() == "system" {
            self.system = Some(actor.id());
        }
    }

    /// Without one, no one could give access again.
    fn assert_admin_remains(&self, now: Timestamp) {
        let is_admin = |actor| {
            self.grants.values().any(|grant| {
                (grant.actor(), grant.level(), grant.scope())
                    == (actor, Level::Admin, Scope::Workspace)
            })
        };
        let one_remains = self
            .tokens
            .values()
            .filter(|token| token.expires_at().is_none_or(|end| end > now))
            .map(Token::actor)
            .any(|actor| !self.deactivated.contains(&actor) && is_admin(actor));

        assert!(one_remains, "no workspace admin has a usable token");
    }

    fn update_lane(&mut self, change: &LaneUpdated) {
        let lane = self.lanes.get_mut(&change.lane).unwrap();

        assert!(!lane.is_archived);
        replace_if(&mut lane.name, change.name.as_ref());
        replace_if(&mut lane.description, change.description.as_ref());
        replace_if(&mut lane.default_status, change.default_status.as_ref());
    }

    fn archive_lane(&mut self, id: LaneId) {
        let has_open_tasks = self
            .tasks
            .values()
            .any(|task| task.lane == id && !task.status_type.is_closed());
        let lane = self.lanes.get_mut(&id).unwrap();

        assert!(!has_open_tasks, "{lane:?}");
        assert!(!lane.is_archived);
        lane.is_archived = true;
    }

    fn update_status(&mut self, change: &StatusUpdated) {
        let status = self.statuses.get_mut(&change.status).unwrap();

        replace_if(&mut status.name, change.name.as_ref());
        replace_if(&mut status.color, change.color.as_ref());
        replace_if(&mut status.description, change.description.as_ref());
        replace_if(&mut status.position, change.position.as_ref());
    }

    fn archive_status(&mut self, id: StatusId) {
        let has_open_tasks = self
            .tasks
            .values()
            .any(|task| task.status == id && !task.status_type.is_closed());
        let is_default = self.lanes.values().any(|lane| lane.default_status == id);
        let status = self.statuses.get_mut(&id).unwrap();

        assert!(!has_open_tasks && !is_default, "{status:?}");
        assert!(!status.is_archived);
        status.is_archived = true;
    }

    /// No task comes into an archived project.
    fn assert_can_come_into(&self, project: Option<ProjectId>) {
        let project = project.map(|project| &self.projects[&project]);

        assert!(
            project.is_none_or(|project| !project.is_archived),
            "{project:?}"
        );
    }

    /// No task moves to an archived status, and the type is that of the status.
    fn assert_can_move_to(&self, status: StatusId, status_type: StatusType) {
        let status = &self.statuses[&status];

        assert!(!status.is_archived, "{status:?}");
        assert_eq!(status.status_type, status_type);
    }

    fn relate(&mut self, new: Relation) {
        let [source, target] = [new.source(), new.target()];
        let is_second = self.relations.values().any(|other| {
            other.relation_type() == new.relation_type()
                && ((other.source(), other.target()) == (source, target)
                    || (new.relation_type() != RelationType::Mentions
                        && (other.source(), other.target()) == (target, source)))
        });

        assert_ne!(source, target, "{new:?}");
        assert!(!is_second, "a second {new:?}");
        assert!(self.tasks.contains_key(&source) && self.tasks.contains_key(&target));
        self.relations.insert(new.id(), new);
    }

    fn comment(&mut self, event: &Event, change: &CommentAdded) {
        let comment = stored_comment(&change.comment);
        let parent = comment.parent.map(|parent| &self.comments[&parent]);

        assert!(
            parent.is_none_or(|parent| parent.task == comment.task && parent.parent.is_none()),
            "{event:?}"
        );
        assert_eq!(comment.author, event.cause.actor);
        assert_eq!(comment.created_at, event.occurred_at);
        self.assert_can_comment(comment.task, change.lane);
        assert_eq!(comment.question, None);

        let (id, task) = (comment.id, comment.task);

        self.await_mentions(&comment, &BTreeSet::new());
        assert_eq!(self.comments.insert(id, comment), None);
        self.read_mentions(task, Some(id));
    }

    fn ask(&mut self, event: &Event, change: &QuestionAsked) {
        let comment = stored_comment(&change.question);
        let question = comment.question.as_ref().unwrap();

        assert_eq!(comment.parent, None);
        assert_eq!(comment.author, event.cause.actor);
        assert_eq!(comment.created_at, event.occurred_at);
        assert_ne!(question.asked, comment.author);
        assert_eq!(question.session, event.cause.session);
        assert!(!self.deactivated.contains(&question.asked), "{event:?}");
        self.assert_can_comment(comment.task, change.lane);

        let (id, task) = (comment.id, comment.task);

        self.await_mentions(&comment, &BTreeSet::new());
        assert_eq!(self.comments.insert(id, comment), None);
        self.read_mentions(task, Some(id));
    }

    fn reply_to_question(&mut self, event: &Event, change: &QuestionReplied) {
        let id = change.last_reply.new.unwrap();
        let reply = &self.comments[&id];
        let last_reply = LastReply {
            id,
            author: reply.author,
            created_at: reply.created_at,
        };

        assert_eq!(reply.parent, Some(change.question), "{event:?}");
        assert_eq!(reply.author, event.cause.actor);

        let comment = self.comments.get_mut(&change.question).unwrap();
        let task = comment.task;
        let question = comment.question.as_mut().unwrap();

        assert_ne!(question.state, QuestionState::Withdrawn, "{event:?}");

        let old = question.last_reply.replace(last_reply);

        assert_eq!(old.map(|reply| reply.id), change.last_reply.old);
        self.assert_can_comment(task, change.lane);
    }

    fn answer(&mut self, event: &Event, change: &QuestionAnswered) {
        let reply = &self.comments[&change.answer.new.unwrap()];

        assert_eq!(reply.parent, Some(change.question), "{event:?}");

        let comment = self.comments.get_mut(&change.question).unwrap();
        let task = comment.task;
        let question = comment.question.as_mut().unwrap();
        let expected = match change.answer.old {
            Some(_) => QuestionState::Answered,
            None => QuestionState::Open,
        };

        assert!([comment.author, question.asked].contains(&event.cause.actor));
        assert_eq!(question.state, expected, "{event:?}");
        question.state = QuestionState::Answered;
        replace(&mut question.answer, &change.answer);
        self.assert_can_comment(task, change.lane);
    }

    fn withdraw(&mut self, event: &Event, change: &QuestionWithdrawn) {
        let comment = self.comments.get_mut(&change.question).unwrap();
        let task = comment.task;
        let question = comment.question.as_mut().unwrap();

        assert_eq!(question.state, QuestionState::Open, "{event:?}");
        question.state = QuestionState::Withdrawn;
        self.assert_can_comment(task, change.lane);
    }

    fn edit_comment(&mut self, event: &Event, change: &CommentEdited) {
        let comment = &self.comments[&change.comment];
        let question = comment
            .parent
            .and_then(|parent| self.comments[&parent].question.as_ref());

        assert_ne!(
            question.and_then(|question| question.answer),
            Some(change.comment),
            "{event:?}"
        );

        let comment = self.comments.get_mut(&change.comment).unwrap();
        let task = comment.task;

        assert_eq!(comment.author, event.cause.actor);
        assert_eq!(change.edited_at.new, Some(event.occurred_at));
        replace(&mut comment.body, &change.body);
        // Two edits can have the same time.
        assert_eq!(comment.edited_at, change.edited_at.old);
        comment.edited_at = change.edited_at.new;
        self.assert_can_comment(task, change.lane);

        let comment = self.comments[&change.comment].clone();
        let old = self.named_actors(change.body.old.as_str());

        self.await_mentions(&comment, &old);
        self.read_mentions(task, Some(change.comment));
    }

    /// A new text gives one event for each actor that the old one did not name.
    fn await_mentions(&mut self, comment: &StoredComment, old: &BTreeSet<ActorId>) {
        if comment.origin == Origin::Internal {
            let named = self.named_actors(comment.body.as_str());
            let new = named.difference(old).map(|actor| (comment.id, *actor));

            self.awaited_mentions.extend(new);
        }
    }

    /// As for the tasks, the texts contain a mention only as a word, perhaps with a
    /// `,` or a `?` after it.
    fn named_actors(&self, text: &str) -> BTreeSet<ActorId> {
        text.split_whitespace()
            .filter_map(|word| word.strip_prefix('@'))
            .map(|handle| handle.trim_end_matches([',', '?']).to_ascii_lowercase())
            .filter_map(|handle| self.handles.get(&handle).copied())
            .collect()
    }

    fn mention_actor(&mut self, event: &Event, change: CommentMentioned) {
        let is_awaited = self
            .awaited_mentions
            .remove(&(change.comment, change.actor));
        let comment = &self.comments[&change.comment];

        assert!(is_awaited, "{event:?}");
        assert_eq!(comment.author, event.cause.actor);
        self.assert_can_comment(comment.task, change.lane);
    }

    fn artifact(&mut self, event: &Event, change: &ArtifactAdded) {
        let artifact = stored_artifact(&change.artifact);
        let parent = artifact.parent;

        if let ArtifactParent::Comment { comment, task } = parent {
            assert_eq!(self.comments[&comment].task, task);
        }

        if let Some(older) = artifact.replaces {
            let older = &self.artifacts[&older];

            assert!(!older.is_archived);
            assert_eq!(older.parent.task(), parent.task());
            assert_eq!(older.parent.project(), parent.project());
        }

        assert_eq!(artifact.created_by, event.cause.actor);
        assert_eq!(artifact.created_at, event.occurred_at);
        self.assert_is_work_of(parent, change.lane);
        assert_eq!(self.artifacts.insert(artifact.id, artifact), None);
    }

    fn set_archived(&mut self, change: ArtifactArchiving, is_archived: bool) {
        let artifact = self.artifacts.get_mut(&change.artifact).unwrap();
        let parent = artifact.parent;

        assert_ne!(artifact.is_archived, is_archived);
        artifact.is_archived = is_archived;
        self.assert_is_work_of(parent, change.lane);
    }

    fn assert_is_work_of(&self, parent: ArtifactParent, lane: Option<LaneId>) {
        assert_eq!(parent.task().map(|task| self.tasks[&task].lane), lane);

        if let Some(project) = parent.project() {
            assert!(self.projects.contains_key(&project));
        }

        assert!(lane.is_none_or(|lane| !self.lanes[&lane].is_archived));
    }

    fn assert_can_comment(&self, task: TaskId, lane: LaneId) {
        assert_eq!(self.tasks[&task].lane, lane);
        assert!(!self.lanes[&lane].is_archived);
    }

    /// Follows a new text of a task: a comment, or the description. Only the new
    /// text adds relations, and any text of the task can keep one.
    fn read_mentions(&mut self, id: TaskId, changed: Option<CommentId>) {
        let description = self.tasks[&id]
            .description
            .as_ref()
            .map(|description| (None, description.origin, &description.text));
        let comments = self
            .comments
            .values()
            .filter(|comment| comment.task == id)
            .map(|comment| (Some(comment.id), comment.origin, &comment.body));
        let mut new = BTreeSet::new();
        let mut all = BTreeSet::new();

        for (place, origin, text) in description.into_iter().chain(comments) {
            if origin == Origin::Internal {
                let named = self.named_tasks(id, text.as_str());

                if place == changed {
                    new.clone_from(&named);
                }

                all.extend(named);
            }
        }

        let mentioned = self.mentioned.entry(id).or_default();

        mentioned.retain(|task| all.contains(task));
        mentioned.extend(new);
    }

    /// The tasks that a text names now, except its own. The texts contain a
    /// mention only as a word, so this needs no Markdown.
    fn named_tasks(&self, own: TaskId, text: &str) -> BTreeSet<TaskId> {
        let keys: BTreeSet<_> = text
            .split_whitespace()
            .filter_map(|word| word.strip_prefix('#'))
            .collect();

        self.tasks
            .values()
            .map(|other| (other.key.to_string(), other.id))
            .chain(self.old_keys.iter().map(|(key, id)| (key.clone(), *id)))
            .filter(|(key, other)| *other != own && keys.contains(key.as_str()))
            .map(|(_, other)| other)
            .collect()
    }

    fn blockers(&self, task: TaskId) -> Vec<TaskId> {
        self.relations
            .values()
            .filter(|relation| relation.relation_type() == RelationType::Blocks)
            .filter(|relation| relation.target() == task)
            .map(Relation::source)
            .collect()
    }

    /// All tasks with an open blocker.
    fn blocked(&self) -> BTreeSet<TaskId> {
        self.relations
            .values()
            .filter(|relation| relation.relation_type() == RelationType::Blocks)
            .filter(|relation| !self.tasks[&relation.source()].status_type.is_closed())
            .map(Relation::target)
            .collect()
    }

    /// All tasks with a direct open sub-task.
    fn parents_of_open(&self) -> BTreeSet<TaskId> {
        self.tasks
            .values()
            .filter(|task| !task.status_type.is_closed())
            .filter_map(|task| task.parent)
            .collect()
    }

    fn assert_can_take(
        &self,
        event: &Event,
        change: &AssignmentChange,
        nexts: &BTreeMap<String, Next>,
    ) {
        let caller = event.cause.actor;
        let task = &self.tasks[&change.of.task];
        let taken = change.assignment.new.as_ref().unwrap();
        let hold = taken.hold.as_ref().unwrap();

        assert!(!task.status_type.is_closed(), "{event:?}");
        assert!(
            task.assignment
                .as_ref()
                .is_none_or(|Assignment { assignee, hold }| *assignee == caller && hold.is_none()),
            "{event:?} takes {task:?}"
        );
        assert_eq!(taken.assignee, caller);
        assert_eq!(hold.session, event.cause.session);
        assert_eq!(hold.taken_at, event.occurred_at);

        let next = event
            .cause
            .request_id
            .as_ref()
            .and_then(|id| nexts.get(id.as_str()));

        if let Some(next) = next {
            assert_eq!(
                Some(change.of.task),
                self.first_free_for(caller, next),
                "{event:?}"
            );
        }
    }

    fn first_free_for(&self, actor: ActorId, next: &Next) -> Option<TaskId> {
        let grants = self.grants.values().filter(|grant| grant.actor() == actor);
        let access = Access::new(grants.cloned().collect());
        let blocked = self.blocked();
        let parents = self.parents_of_open();

        self.tasks
            .values()
            .cloned()
            .map(Task::from_stored)
            .filter(|task| access.permits(Level::Work, Scope::Lane(task.lane())))
            .filter(|task| !blocked.contains(&task.id()) && !parents.contains(&task.id()))
            .filter(|task| task.status_type() == next.status_type)
            .filter(|task| {
                next.lanes.is_empty()
                    || next
                        .lanes
                        .iter()
                        .any(|key| key == task.key().lane().as_str())
            })
            .filter(|task| task.is_free_for(actor, Obstacles::default()))
            .min_by_key(|task| (Reverse(task.priority()), task.created_at(), task.id()))
            .map(|task| task.id())
    }

    /// New data cannot use an archived label or one of a different lane.
    fn assert_can_get(&self, lane: LaneId, labels: BTreeSet<LabelId>) {
        for label in labels {
            let label = &self.labels[&label];

            assert!(!label.is_archived, "{label:?}");
            assert!(
                [Scope::Workspace, Scope::Lane(lane)].contains(&label.scope),
                "{label:?}"
            );
        }
    }

    /// One name must not mean two labels for one task.
    fn assert_name_is_unique(&self, label: LabelId) {
        let label = &self.labels[&label];

        for other in self.labels.values().filter(|other| other.id != label.id) {
            let share_tasks = other.scope == label.scope
                || [other.scope, label.scope].contains(&Scope::Workspace);

            assert!(
                !share_tasks || !other.name.is_same_name(&label.name),
                "{label:?} and {other:?}"
            );
        }
    }

    /// The rules that no event can break, not even in the middle of a command.
    fn assert_rules(&self, event: &Event) {
        for task in self.tasks.values() {
            let parent = task.parent.map(|parent| &self.tasks[&parent]);

            assert!(
                task.status_type.is_closed()
                    || parent.is_none_or(|parent| !parent.status_type.is_closed()),
                "{} is open below a closed task after {event:?}",
                task.key
            );
        }

        assert_no_loop("parents", &self.tasks, |task| {
            self.tasks[&task].parent.into_iter().collect()
        });
        assert_no_loop("blockers", &self.tasks, |task| self.blockers(task));
    }

    /// The rules that a command obeys at its end.
    fn end_command(&self) {
        // The commands of a sample have no `request_id`, so their ends are not known.
        assert!(
            self.command.is_none() || self.awaited_mentions.is_empty(),
            "no event for the mentions {:?} of the command {:?}",
            self.awaited_mentions,
            self.command
        );

        for task in self.tasks.values() {
            assert!(
                !task.status_type.is_closed() || task.assignment.is_none(),
                "{} is closed and assigned after the command {:?}",
                task.key,
                self.command
            );
            assert!(
                task.assignment
                    .as_ref()
                    .is_none_or(|assignment| !self.deactivated.contains(&assignment.assignee)),
                "{} is assigned to a deactivated actor after the command {:?}",
                task.key,
                self.command
            );
            assert_eq!(self.statuses[&task.status].lane, task.lane, "{}", task.key);
            assert_eq!(self.lanes[&task.lane].key, *task.key.lane());

            for label in &task.labels {
                let scope = self.labels[label].scope;

                assert!(
                    [Scope::Workspace, Scope::Lane(task.lane)].contains(&scope),
                    "{} has the label of a different lane",
                    task.key
                );
            }
        }

        let mut mentions: BTreeMap<_, BTreeSet<_>> = self
            .tasks
            .keys()
            .map(|task| (*task, BTreeSet::new()))
            .collect();

        for relation in self.relations.values() {
            if relation.relation_type() == RelationType::Mentions {
                mentions
                    .get_mut(&relation.source())
                    .unwrap()
                    .insert(relation.target());
            }
        }

        assert_eq!(
            mentions, self.mentioned,
            "after the command {:?}",
            self.command
        );
    }

    /// Compares what each number that a lane gave finds in the store.
    fn assert_same_keys(&self, reader: &dyn Reader) {
        let keys: BTreeMap<_, _> = self
            .tasks
            .values()
            .map(|task| (task.key.to_string(), task.id))
            .chain(self.old_keys.clone())
            .collect();
        let mut found = BTreeMap::new();

        for lane in reader.lanes().unwrap() {
            for number in 1..reader.next_task_number(lane.id()).unwrap().get() {
                let key = TaskKey::parse(&format!("{}-{number}", lane.key())).unwrap();
                let task = reader.task_by_key(&key).unwrap();

                found.extend(task.map(|saved| (key.to_string(), saved.task.id())));
            }
        }

        assert_eq!(found, keys);
    }

    fn assert_is_state_of(self, reader: &dyn Reader) {
        let tasks: BTreeMap<_, _> = all_tasks(reader)
            .into_iter()
            .map(|task| (task.id(), task))
            .collect();

        assert_eq!(
            tasks.keys().collect::<Vec<_>>(),
            self.tasks.keys().collect::<Vec<_>>()
        );

        self.assert_same_keys(reader);
        assert_eq!(self.awaited_mentions, BTreeSet::new());

        let mut relations = BTreeMap::new();
        let mut comments = BTreeMap::new();
        let mut artifacts = BTreeMap::new();
        let mut add_artifacts = |parent| {
            let selection = ArtifactSelection {
                parent,
                with_archived: true,
                after: None,
                limit: u32::MAX,
            };

            for listed in reader.artifacts(&selection).unwrap() {
                artifacts.insert(listed.artifact.id(), stored_artifact(&listed.artifact));
            }
        };

        for (id, task) in self.tasks {
            let expected = SavedTask {
                task: Task::from_stored(task),
                version: self.versions[&id],
            };

            assert_eq!(reader.task(id).unwrap(), Some(expected));

            for relation in reader.relations(id).unwrap() {
                relations.insert(relation.id(), relation);
            }

            add_artifacts(ArtifactParent::Task(id));

            let of_task = CommentSelection {
                task: id,
                after: None,
                limit: u32::MAX,
            };

            for listed in reader.comments(&of_task).unwrap() {
                comments.insert(listed.comment.id(), stored_comment(&listed.comment));
            }
        }

        for (id, display_name) in self.actors {
            let actor = reader.actor(id).unwrap().unwrap();

            assert_eq!(*actor.display_name(), display_name);
            assert_eq!(
                actor.state() == ActorState::Deactivated,
                self.deactivated.contains(&id)
            );
        }

        let grants: BTreeMap<_, _> = reader
            .all_grants()
            .unwrap()
            .into_iter()
            .map(|listed| (listed.grant.id(), listed.grant))
            .collect();

        let labels: BTreeMap<_, _> = reader
            .labels()
            .unwrap()
            .iter()
            .map(|label| (label.id(), stored_label(label)))
            .collect();

        let projects: BTreeMap<_, _> = reader
            .projects()
            .unwrap()
            .iter()
            .map(|project| (project.id(), stored_project(project)))
            .collect();

        for project in projects.keys() {
            add_artifacts(ArtifactParent::Project(*project));
        }

        let lanes: BTreeMap<_, _> = reader
            .lanes()
            .unwrap()
            .iter()
            .map(|lane| (lane.id(), stored_lane(lane)))
            .collect();

        let statuses: BTreeMap<_, _> = lanes
            .keys()
            .flat_map(|lane| reader.lane_statuses(*lane).unwrap())
            .map(|status| (status.id(), stored_status(&status)))
            .collect();

        assert_eq!(reader.workspace().unwrap(), self.workspace);
        assert_eq!(grants, self.grants);
        assert_eq!(statuses, self.statuses);
        assert_eq!(relations, self.relations);
        assert_eq!(projects, self.projects);
        assert_eq!(comments, self.comments);
        assert_eq!(artifacts, self.artifacts);
        assert_eq!(lanes, self.lanes);
        assert_eq!(labels, self.labels);
    }
}

/// Checks that no path of links comes back to its start.
fn assert_no_loop(
    name: &str,
    tasks: &BTreeMap<TaskId, StoredTask>,
    next: impl Fn(TaskId) -> Vec<TaskId>,
) {
    // Remove the tasks without a link to a remaining task, until none is left.
    let mut links: BTreeMap<_, _> = tasks.keys().map(|task| (*task, next(*task))).collect();

    while !links.is_empty() {
        let before = links.len();
        let remaining: BTreeSet<_> = links.keys().copied().collect();

        links.retain(|_, links| links.iter().any(|link| remaining.contains(link)));

        let keys: Vec<_> = links
            .keys()
            .map(|task| tasks[task].key.to_string())
            .collect();

        assert!(links.len() < before, "a loop of {name} in {keys:?}");
    }
}

/// Follows a change, and checks its old value.
fn replace<T: Clone + Debug + PartialEq>(value: &mut T, change: &Replaced<T>) {
    assert_eq!(*value, change.old, "the old value of {change:?}");
    assert_ne!(change.old, change.new, "a change that changes nothing");

    value.clone_from(&change.new);
}

fn replace_if<T: Clone + Debug + PartialEq>(value: &mut T, change: Option<&Replaced<T>>) {
    if let Some(change) = change {
        replace(value, change);
    }
}

fn stored_task(task: &Task) -> StoredTask {
    StoredTask {
        id: task.id(),
        key: task.key().clone(),
        title: task.title().clone(),
        description: task.description().cloned(),
        lane: task.lane(),
        status: task.status(),
        status_type: task.status_type(),
        parent: task.parent(),
        project: task.project(),
        priority: task.priority(),
        labels: task.labels().clone(),
        due_at: task.due_at(),
        assignment: task.assignment().cloned(),
        origin: task.origin(),
        external_ref: task.external_ref().cloned(),
        metadata: task.metadata().clone(),
        created_by: task.created_by(),
        created_at: task.created_at(),
        updated_at: task.updated_at(),
    }
}

fn stored_artifact(artifact: &Artifact) -> StoredArtifact {
    StoredArtifact {
        id: artifact.id(),
        parent: artifact.parent(),
        title: artifact.title().clone(),
        content: artifact.content().clone(),
        usage: artifact.usage(),
        kind: artifact.kind().cloned(),
        origin: artifact.origin(),
        replaces: artifact.replaces(),
        created_by: artifact.created_by(),
        created_at: artifact.created_at(),
        is_archived: artifact.is_archived(),
    }
}

fn stored_comment(comment: &Comment) -> StoredComment {
    StoredComment {
        id: comment.id(),
        task: comment.task(),
        parent: comment.parent(),
        body: comment.body().clone(),
        author: comment.author(),
        origin: comment.origin(),
        created_at: comment.created_at(),
        edited_at: comment.edited_at(),
        question: comment.question().cloned(),
    }
}

fn stored_lane(lane: &Lane) -> StoredLane {
    StoredLane {
        id: lane.id(),
        key: lane.key().clone(),
        name: lane.name().clone(),
        description: lane.description().cloned(),
        default_status: lane.default_status(),
        is_archived: lane.is_archived(),
    }
}

fn stored_status(status: &Status) -> StoredStatus {
    StoredStatus {
        id: status.id(),
        lane: status.lane(),
        name: status.name().clone(),
        status_type: status.status_type(),
        position: status.position(),
        color: status.color().cloned(),
        description: status.description().cloned(),
        is_archived: status.is_archived(),
    }
}

fn stored_project(project: &Project) -> StoredProject {
    StoredProject {
        id: project.id(),
        name: project.name().clone(),
        description: project.description().cloned(),
        status: project.status(),
        target_at: project.target_at(),
        is_archived: project.is_archived(),
    }
}

fn stored_label(label: &Label) -> StoredLabel {
    StoredLabel {
        id: label.id(),
        scope: label.scope(),
        name: label.name().clone(),
        color: label.color().cloned(),
        description: label.description().cloned(),
        is_archived: label.is_archived(),
    }
}
