use std::{
    collections::{BTreeMap, BTreeSet},
    mem,
};

use thiserror::Error;

use super::{
    Blockers, Description, HolderCheck, HolderCheckError, Label, LabelChoice, LabelError, LinkLoop,
    OpenSubTasks, ParentClosed, Priority, SavedTask, Task, Title, link_loop, sub_tasks,
};
use crate::{
    Changed, Edit, LaneId, LongText, ProjectId, TaskId, Timestamp,
    access::Origin,
    edit::replace,
    events::{
        EventData, EventNumber, Replaced, TaskLabelsChanged, TaskOfLane, TaskParentChanged,
        TaskProjectChanged, TaskStatusChanged, TaskUpdated,
    },
    flow::{Status, StatusChoice, StatusError, StatusType},
    planning::{Project, ProjectArchived},
};

/// The new values of a task. It keeps each value that is `None` or `Keep`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Task` describe the values")]
pub struct TaskUpdate {
    pub title: Option<Title>,
    pub description: Edit<LongText>,
    pub priority: Option<Priority>,
    pub due_at: Edit<Timestamp>,
    /// The labels that the task must have after the change.
    pub add_labels: Vec<LabelChoice>,
    /// The labels that it must not have. One label cannot be in both lists.
    pub remove_labels: Vec<LabelChoice>,
    pub parent: Edit<NewParent>,
    pub project: Edit<Project>,
}

/// A new parent of a task, with the facts for the check of a loop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewParent {
    /// The parent.
    pub task: Task,
    /// Each parent link on the path from the parent upward, as the sub-task and
    /// its parent.
    pub ancestors: Vec<(TaskId, TaskId)>,
}

/// The caller read a different version of the task (R3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("the task has the version {}, and not {}", current.get(), expected.get())]
pub struct VersionConflict {
    /// The version that the caller read.
    pub expected: EventNumber,
    /// The version of the task now.
    pub current: EventNumber,
}

/// The reason that a task does not get new content.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[expect(missing_docs, reason = "each error describes itself")]
pub enum UpdateTaskError {
    #[error(transparent)]
    VersionConflict(#[from] VersionConflict),
    #[error(transparent)]
    Label(#[from] LabelError),
    #[error(transparent)]
    Loop(#[from] LinkLoop),
    #[error(transparent)]
    ParentClosed(#[from] ParentClosed),
    #[error(transparent)]
    ProjectArchived(#[from] ProjectArchived),
}

/// What the caller decides about the open sub-tasks of a task that it cancels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SubTaskChoice {
    /// Refuse the command if there is one.
    #[default]
    Keep,
    /// Cancel them too, at all depths.
    Cancel,
}

impl SubTaskChoice {
    /// The choice that has an effect for a new status of this type. Only a task
    /// that is canceled can cancel its sub-tasks.
    #[must_use]
    pub fn for_status_type(self, new: StatusType) -> Self {
        if new == StatusType::Canceled {
            self
        } else {
            Self::Keep
        }
    }
}

/// The facts for a new status of a task.
#[derive(Clone, Debug, Default)]
pub struct StatusFacts {
    /// All statuses of the lane of the task, and of the lane of each open
    /// sub-task.
    pub statuses: BTreeMap<LaneId, Vec<Status>>,
    /// The parent of the task.
    pub parent: Option<Task>,
    /// The open sub-tasks at all depths. Each one comes after its own parent.
    pub sub_tasks: Vec<Task>,
    /// The blockers of each task that this task or an open sub-task blocks.
    pub blockers: Blockers,
    /// The direct open sub-tasks of the parent, of the task and of each open
    /// sub-task.
    pub open: OpenSubTasks,
}

/// The result of a new status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedStatus {
    /// The sub-tasks that the caller chose to cancel. Each one comes before its
    /// own parent, and all come before the task, so that no open work is ever
    /// below closed work.
    pub canceled: Vec<Changed<Task>>,
    /// The task itself.
    pub task: Changed<Task>,
}

/// The reason that a task does not get a different status.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[expect(missing_docs, reason = "each error describes itself")]
pub enum SetStatusError {
    #[error(transparent)]
    VersionConflict(#[from] VersionConflict),
    #[error(transparent)]
    Status(#[from] StatusError),
    #[error(transparent)]
    Holder(#[from] HolderCheckError),
    #[error(transparent)]
    ParentClosed(#[from] ParentClosed),
    #[error("the task has open sub-tasks")]
    SubTasksOpen {
        /// The new status is `canceled`, so the caller can cancel the sub-tasks
        /// with the same command.
        can_cancel: bool,
    },
    /// Only a move between lanes gives this one.
    #[error("the task is already in the lane, so it does not get the selected status")]
    AlreadyInLane,
}

impl SavedTask {
    /// Changes the content of the task. `expected` is the version that the
    /// caller read, `author` is the origin of the caller, and `labels` has all
    /// labels that the caller can use. `open` has the direct open sub-tasks of the
    /// parent that the task has now.
    ///
    /// # Errors
    ///
    /// Refuses each version except the current one, also if the command changes
    /// nothing. Refuses a label that the task cannot get, one that the update
    /// also removes, a loop of parents, an open task below a closed parent, and
    /// an archived project that the task does not have yet.
    pub fn update(
        &self,
        expected: EventNumber,
        update: TaskUpdate,
        author: Origin,
        labels: &[Label],
        open: OpenSubTasks,
        now: Timestamp,
    ) -> Result<Changed<Task>, UpdateTaskError> {
        self.check_version(expected)?;

        let TaskUpdate {
            title,
            description,
            priority,
            due_at,
            add_labels,
            remove_labels,
            parent,
            project,
        } = update;
        let mut task = self.task.clone();
        let values = &mut task.0;
        let content = TaskUpdated {
            of: TaskOfLane::of(&self.task),
            title: title.and_then(|title| replace(&mut values.title, title)),
            description: self
                .task
                .edited_description(description, author)
                .apply(&mut values.description),
            priority: priority.and_then(|priority| replace(&mut values.priority, priority)),
            due_at: due_at.apply(&mut values.due_at),
        };

        let has_new_content = task != self.task;
        let mut new_labels = task.labels().clone();
        let mut added = BTreeSet::new();

        for choice in &add_labels {
            added.insert(choice.add_to(&mut new_labels, task.lane(), labels)?);
        }

        for choice in &remove_labels {
            choice.remove_from(&mut new_labels, &added, task.lane(), labels)?;
        }

        let new_labels = replace(&mut task.0.labels, new_labels);

        if has_new_content || new_labels.is_some() {
            task.0.updated_at = now;
        }

        let content = has_new_content.then_some(EventData::TaskUpdated(content));
        let new_labels = new_labels.map(|labels| {
            EventData::TaskLabelsChanged(TaskLabelsChanged {
                of: TaskOfLane::of(&task),
                labels,
            })
        });
        let parent = self.task.checked_parent(parent)?;
        let project = self.task.checked_project(project)?;

        Ok(
            Changed::existing(task, content.into_iter().chain(new_labels))
                .and_then(|task| task.with_parent(parent, open, now))
                .and_then(|task| task.with_project(project, now)),
        )
    }

    /// Moves the task to a status of its lane. `expected` is the version that
    /// the caller read.
    ///
    /// # Errors
    ///
    /// Refuses each version except the current one, and a status that the lane
    /// does not have or that is archived. Refuses to close a task above open work, and to open one
    /// below closed work (R6).
    pub fn set_status(
        &self,
        expected: EventNumber,
        choice: &StatusChoice,
        sub_tasks: SubTaskChoice,
        facts: StatusFacts,
        now: Timestamp,
    ) -> Result<ChangedStatus, SetStatusError> {
        self.check_version(expected)?;

        let status = find_status(&facts.statuses, self.task.lane(), choice)?.clone();
        let unchanged = Changed::existing(self.task.clone(), []);

        with_status(unchanged, &status, sub_tasks, facts, now)
    }

    /// Moves the task like `set_status`, and also releases it.
    ///
    /// # Errors
    ///
    /// Refuses what `set_status` and `Task::release` refuse.
    pub fn set_status_and_release(
        &self,
        expected: EventNumber,
        choice: &StatusChoice,
        sub_tasks: SubTaskChoice,
        facts: StatusFacts,
        check: &HolderCheck<'_>,
        now: Timestamp,
    ) -> Result<ChangedStatus, SetStatusError> {
        self.check_version(expected)?;
        self.task.check_holder(check)?;

        let ChangedStatus { canceled, task } =
            self.set_status(expected, choice, sub_tasks, facts, now)?;

        Ok(ChangedStatus {
            canceled,
            task: task.and_then(|task| task.without_assignment(None, now)),
        })
    }

    pub(super) fn check_version(&self, expected: EventNumber) -> Result<(), VersionConflict> {
        if expected != self.version {
            return Err(VersionConflict {
                expected,
                current: self.version,
            });
        }

        Ok(())
    }
}

impl Task {
    /// Gives a new description its origin. The same text is not a new one, so it
    /// keeps the origin that it has. Otherwise a repeated text would become the
    /// text of a different author.
    fn edited_description(&self, edit: Edit<LongText>, author: Origin) -> Edit<Description> {
        match edit {
            Edit::Set(text) if self.description().is_some_and(|old| old.text == text) => Edit::Keep,
            Edit::Set(text) => Edit::Set(Description {
                text,
                origin: author.of_new_object(Some(self.origin())),
            }),
            Edit::Keep => Edit::Keep,
            Edit::Clear => Edit::Clear,
        }
    }

    /// Checks the new parent of this task.
    fn checked_parent(&self, parent: Edit<NewParent>) -> Result<Edit<TaskId>, UpdateTaskError> {
        Ok(match parent {
            Edit::Keep => Edit::Keep,
            Edit::Clear => Edit::Clear,
            Edit::Set(NewParent { task, ancestors }) => {
                link_loop::refuse(self.id(), task.id(), &ancestors)?;
                sub_tasks::refuse_closed(Some(&task), self.status_type().is_closed())?;

                Edit::Set(task.id())
            }
        })
    }

    fn with_parent(
        &self,
        parent: Edit<TaskId>,
        mut open: OpenSubTasks,
        now: Timestamp,
    ) -> Changed<Self> {
        let mut task = self.clone();
        let Some(parent) = parent.apply(&mut task.0.parent) else {
            return Changed::existing(task, []);
        };
        let event = TaskParentChanged {
            of: TaskOfLane::of(&task),
            parent,
        };
        let is_open = !task.status_type().is_closed();

        task.0.updated_at = now;

        Changed::existing(task, [EventData::TaskParentChanged(event)]).calculate(|_| {
            // Only an open task is one of the open sub-tasks.
            is_open.then(|| open.follow_parent(&event)).flatten()
        })
    }

    /// Checks the new project of this task. An archived one keeps the tasks that
    /// it has.
    fn checked_project(&self, project: Edit<Project>) -> Result<Edit<ProjectId>, ProjectArchived> {
        Ok(match project {
            Edit::Keep => Edit::Keep,
            Edit::Clear => Edit::Clear,
            Edit::Set(project) => {
                if self.project() != Some(project.id()) {
                    project.check_new_task()?;
                }

                Edit::Set(project.id())
            }
        })
    }

    fn with_project(&self, project: Edit<ProjectId>, now: Timestamp) -> Changed<Self> {
        let mut task = self.clone();
        let Some(project) = project.apply(&mut task.0.project) else {
            return Changed::existing(task, []);
        };
        let event = TaskProjectChanged {
            of: TaskOfLane::of(&task),
            project,
        };

        task.0.updated_at = now;

        Changed::existing(task, [EventData::TaskProjectChanged(event)])
    }

    /// Decides what a different status changes. Each command that gives a task
    /// a different status must come here, except a move to a different lane that
    /// keeps the type. A task that closes is always released.
    fn move_to(
        &self,
        status: &Status,
        blockers: &mut Blockers,
        open: &mut OpenSubTasks,
        now: Timestamp,
    ) -> Changed<Self> {
        let mut task = self.clone();
        let Some(status_change) = replace(&mut task.0.status, status.id()) else {
            return Changed::existing(task, []);
        };

        let old_type = mem::replace(&mut task.0.status_type, status.status_type());
        let event = TaskStatusChanged {
            of: TaskOfLane::of(&task),
            status: status_change,
            status_type: Replaced {
                old: old_type,
                new: status.status_type(),
            },
        };

        task.0.updated_at = now;

        let moved =
            Changed::existing(task, [EventData::TaskStatusChanged(event)]).calculate(|_| {
                let mut effects = blockers.follow(&event);

                effects.extend(open.follow_status(self.parent(), &event));

                effects
            });

        if status.status_type().is_closed() {
            moved.and_then(|task| task.without_assignment(None, now))
        } else {
            moved
        }
    }
}

/// Gives a task a status, and checks the rules for its parent and its sub-tasks.
/// `task` has the earlier changes of the same command.
pub(super) fn with_status(
    task: Changed<Task>,
    status: &Status,
    sub_tasks: SubTaskChoice,
    facts: StatusFacts,
    now: Timestamp,
) -> Result<ChangedStatus, SetStatusError> {
    let StatusFacts {
        statuses,
        parent,
        sub_tasks: open_sub_tasks,
        mut blockers,
        mut open,
    } = facts;
    let new_type = status.status_type();

    sub_tasks::refuse_closed(parent.as_ref(), new_type.is_closed())?;

    let cancels = sub_tasks.for_status_type(new_type) == SubTaskChoice::Cancel;

    if new_type.is_closed() && !cancels && !open_sub_tasks.is_empty() {
        return Err(SetStatusError::SubTasksOpen {
            can_cancel: new_type == StatusType::Canceled,
        });
    }

    let to_cancel = if cancels { open_sub_tasks } else { Vec::new() };
    let canceled: Result<_, SetStatusError> = to_cancel
        .iter()
        .rev()
        .map(|task| {
            let choice = StatusChoice::Type(StatusType::Canceled);
            let status = find_status(&statuses, task.lane(), &choice)?;

            Ok(task.move_to(status, &mut blockers, &mut open, now))
        })
        .collect();

    Ok(ChangedStatus {
        canceled: canceled?,
        task: task.and_then(|task| task.move_to(status, &mut blockers, &mut open, now)),
    })
}

/// Finds the selected status among the statuses of a lane.
fn find_status<'a>(
    statuses: &'a BTreeMap<LaneId, Vec<Status>>,
    lane: LaneId,
    choice: &StatusChoice,
) -> Result<&'a Status, StatusError> {
    choice.select(lane, statuses.get(&lane).map_or(&[], Vec::as_slice))
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, slice::from_ref};

    use uuid::Uuid;

    use super::*;
    use crate::{
        ActorId, LabelId, Name, StatusId,
        access::Scope,
        flow::StoredStatus,
        planning::NewProject,
        work::{Metadata, StoredLabel, StoredTask, TaskKey},
    };

    const LANE: LaneId = LaneId::new(Uuid::from_u128(1));
    const VERSION: EventNumber = EventNumber::new(40);
    const CREATED: Timestamp = Timestamp::from_unix_millis(5);
    const NOW: Timestamp = Timestamp::from_unix_millis(9);

    fn status(id: u128, lane: LaneId, name: &str, status_type: StatusType) -> Status {
        Status::from_stored(StoredStatus {
            id: StatusId::new(Uuid::from_u128(id)),
            lane,
            name: Name::new(name).unwrap(),
            status_type,
            position: u32::try_from(id).unwrap(),
            color: None,
            description: None,
            is_archived: false,
        })
    }

    fn statuses() -> [Status; 4] {
        [
            status(10, LANE, "Todo", StatusType::Todo),
            status(11, LANE, "Planning", StatusType::Active),
            status(12, LANE, "Execute", StatusType::Active),
            status(13, LANE, "Done", StatusType::Done),
        ]
    }

    /// A task in Todo.
    fn saved() -> SavedTask {
        SavedTask {
            task: Task::from_stored(StoredTask {
                id: TaskId::new(Uuid::from_u128(2)),
                key: TaskKey::parse("ENG-12").unwrap(),
                title: title("Fix login"),
                description: Some(description("It fails.")),
                lane: LANE,
                status: statuses()[0].id(),
                status_type: StatusType::Todo,
                parent: None,
                project: None,
                priority: Priority::Medium,
                labels: BTreeSet::new(),
                due_at: None,
                assignment: None,
                origin: Origin::Internal,
                external_ref: None,
                metadata: Metadata::default(),
                created_by: ActorId::new(Uuid::from_u128(3)),
                created_at: CREATED,
                updated_at: CREATED,
            }),
            version: VERSION,
        }
    }

    fn facts(statuses: &[Status]) -> StatusFacts {
        StatusFacts {
            statuses: [(LANE, statuses.to_vec())].into(),
            ..StatusFacts::default()
        }
    }

    fn update_of(before: &SavedTask, update: TaskUpdate) -> Result<Changed<Task>, UpdateTaskError> {
        before.update(
            VERSION,
            update,
            Origin::Internal,
            &[],
            OpenSubTasks::default(),
            NOW,
        )
    }

    fn description(text: &str) -> Description {
        Description {
            text: LongText::new(text).unwrap(),
            origin: Origin::Internal,
        }
    }

    fn title(text: &str) -> Title {
        Title::new(text).unwrap()
    }

    fn named(name: &str) -> StatusChoice {
        StatusChoice::Name(Name::new(name).unwrap())
    }

    #[test]
    fn an_update_changes_and_records_only_the_different_values() {
        let before = saved();
        let update = TaskUpdate {
            title: Some(title("Fix the login")),
            description: Edit::Clear,
            // The task has this value already.
            priority: Some(Priority::Medium),
            due_at: Edit::Set(NOW),
            ..TaskUpdate::default()
        };
        let changed = update_of(&before, update).unwrap();
        let task = changed.object();

        assert_eq!(task.title(), &title("Fix the login"));
        assert_eq!(task.description(), None);
        assert_eq!(task.due_at(), Some(NOW));
        assert_eq!((task.created_at(), task.updated_at()), (CREATED, NOW));
        assert_eq!(
            changed.events(),
            [EventData::TaskUpdated(TaskUpdated {
                of: TaskOfLane {
                    task: before.task.id(),
                    lane: LANE
                },
                title: Some(Replaced {
                    old: title("Fix login"),
                    new: title("Fix the login"),
                }),
                description: Some(Replaced {
                    old: Some(description("It fails.")),
                    new: None,
                }),
                priority: None,
                due_at: Some(Replaced {
                    old: None,
                    new: Some(NOW),
                }),
            })]
        );
    }

    #[test]
    fn an_update_to_the_same_values_changes_nothing() {
        let before = saved();

        for update in [
            TaskUpdate::default(),
            TaskUpdate {
                title: Some(title("Fix login")),
                description: Edit::Set(LongText::new("It fails.").unwrap()),
                priority: Some(Priority::Medium),
                due_at: Edit::Clear,
                ..TaskUpdate::default()
            },
        ] {
            let changed = update_of(&before, update).unwrap();

            assert_eq!(changed.object(), &before.task);
            assert_eq!(changed.events(), []);
        }
    }

    fn project(id: u128) -> Project {
        let new = NewProject {
            id: ProjectId::new(Uuid::from_u128(id)),
            name: Name::new("Launch").unwrap(),
            description: None,
            target_at: None,
        };

        Project::create(new, &[]).unwrap().object().clone()
    }

    #[test]
    fn an_archived_project_keeps_its_tasks_but_gets_no_new_one() {
        let project = project(20);
        let archived = project.archive().object().clone();
        let update = |before: &SavedTask, project: Edit<Project>| {
            let update = TaskUpdate {
                project,
                ..TaskUpdate::default()
            };

            update_of(before, update)
        };
        let before = saved();
        let added = update(&before, Edit::Set(project.clone())).unwrap();
        let event = |old, new| {
            EventData::TaskProjectChanged(TaskProjectChanged {
                of: TaskOfLane::of(&before.task),
                project: Replaced { old, new },
            })
        };

        assert_eq!(added.object().project(), Some(project.id()));
        assert_eq!(added.object().updated_at(), NOW);
        assert_eq!(added.events(), [event(None, Some(project.id()))]);
        assert_eq!(
            update(&before, Edit::Set(archived.clone())),
            Err(ProjectArchived(project.name().clone()).into())
        );

        let with_project = SavedTask {
            task: added.object().clone(),
            version: VERSION,
        };
        let same = update(&with_project, Edit::Set(archived)).unwrap();
        let removed = update(&with_project, Edit::Clear).unwrap();

        assert_eq!(same.events(), []);
        assert_eq!(removed.object().project(), None);
        assert_eq!(removed.events(), [event(Some(project.id()), None)]);
    }

    #[test]
    fn a_new_description_is_external_if_the_task_or_the_author_is() {
        use Origin::{External, Internal};

        for (of_task, author, expected) in [
            (Internal, Internal, Internal),
            (Internal, External, External),
            (External, Internal, External),
            (External, External, External),
        ] {
            let mut before = saved();

            before.task.0.origin = of_task;

            let update = TaskUpdate {
                description: Edit::Set(LongText::new("Look at #ENG-1.").unwrap()),
                ..TaskUpdate::default()
            };
            let changed = before
                .update(VERSION, update, author, &[], OpenSubTasks::default(), NOW)
                .unwrap();
            let task = changed.object();
            let mentions = usize::from(expected == Internal);

            assert_eq!(task.description().unwrap().origin, expected);
            assert_eq!(task.mentioned_keys().len(), mentions);
            assert_eq!(task.origin(), of_task);
        }
    }

    #[test]
    fn a_status_change_records_both_statuses_and_both_types() {
        let before = saved();
        let [todo, planning, ..] = statuses();
        let changed = before
            .set_status(
                VERSION,
                &named("planning"),
                SubTaskChoice::Keep,
                facts(&statuses()),
                NOW,
            )
            .unwrap()
            .task;
        let task = changed.object();

        assert_eq!(task.status(), planning.id());
        assert_eq!(task.status_type(), StatusType::Active);
        assert_eq!(task.updated_at(), NOW);
        assert_eq!(
            changed.events(),
            [EventData::TaskStatusChanged(TaskStatusChanged {
                of: TaskOfLane {
                    task: before.task.id(),
                    lane: LANE
                },
                status: Replaced {
                    old: todo.id(),
                    new: planning.id(),
                },
                status_type: Replaced {
                    old: StatusType::Todo,
                    new: StatusType::Active,
                },
            })]
        );
    }

    /// The type selects a status, and does not only check the type of the task.
    #[test]
    fn a_type_selects_its_first_status_also_for_a_task_with_this_type() {
        let mut task = saved();
        let [_, planning, execute, _] = statuses();
        let mut set = |choice: StatusChoice| {
            let changed = task
                .set_status(
                    VERSION,
                    &choice,
                    SubTaskChoice::Keep,
                    facts(&statuses()),
                    NOW,
                )
                .unwrap()
                .task;

            task.task = changed.object().clone();
            (task.task.status(), changed.events().len())
        };

        assert_eq!(set(named("Execute")), (execute.id(), 1));
        assert_eq!(
            set(StatusChoice::Type(StatusType::Active)),
            (planning.id(), 1)
        );
        assert_eq!(
            set(StatusChoice::Type(StatusType::Active)),
            (planning.id(), 0)
        );
    }

    #[test]
    fn a_status_of_a_different_lane_is_unknown() {
        let other = LaneId::new(Uuid::from_u128(4));
        let elsewhere = status(20, other, "Todo", StatusType::Todo);

        for choice in [named("Doing"), StatusChoice::Id(elsewhere.id())] {
            let refused = saved().set_status(
                VERSION,
                &choice,
                SubTaskChoice::Keep,
                facts(from_ref(&elsewhere)),
                NOW,
            );

            assert_eq!(refused, Err(StatusError::Unknown(Some(choice)).into()));
        }
    }

    /// The version comes before the rules and before the check for a change.
    #[test]
    fn only_the_current_version_is_accepted() {
        for expected in [39, 41].map(EventNumber::new) {
            let conflict = VersionConflict {
                expected,
                current: VERSION,
            };

            assert_eq!(
                saved().update(
                    expected,
                    TaskUpdate::default(),
                    Origin::Internal,
                    &[],
                    OpenSubTasks::default(),
                    NOW
                ),
                Err(conflict.into())
            );

            for name in ["Todo", "Doing"] {
                assert_eq!(
                    saved().set_status(
                        expected,
                        &named(name),
                        SubTaskChoice::Keep,
                        facts(&statuses()),
                        NOW
                    ),
                    Err(conflict.into())
                );
            }
        }
    }

    fn label(id: u128, scope: Scope, name: &str) -> Label {
        Label::from_stored(StoredLabel {
            id: LabelId::new(Uuid::from_u128(id)),
            scope,
            name: Name::new(name).unwrap(),
            color: None,
            description: None,
            is_archived: false,
        })
    }

    fn label_named(name: &str) -> LabelChoice {
        LabelChoice::Name(Name::new(name).unwrap())
    }

    fn adds(choice: LabelChoice) -> TaskUpdate {
        TaskUpdate {
            add_labels: vec![choice],
            ..TaskUpdate::default()
        }
    }

    #[test]
    fn a_label_change_records_all_labels_before_and_after() {
        let mut before = saved();
        let labels = [
            label(30, Scope::Workspace, "Bug"),
            label(31, Scope::Lane(LANE), "ui"),
            label(32, Scope::Lane(LANE), "api"),
        ];
        let [bug, ui, api] = labels.each_ref().map(Label::id);

        before.task.0.labels = [bug, ui].into();

        let update = TaskUpdate {
            title: Some(title("Fix the login")),
            add_labels: vec![label_named("API"), LabelChoice::Id(bug)],
            remove_labels: vec![label_named("ui")],
            ..TaskUpdate::default()
        };
        let changed = before
            .update(
                VERSION,
                update,
                Origin::Internal,
                &labels,
                OpenSubTasks::default(),
                NOW,
            )
            .unwrap();

        assert_eq!(changed.object().labels(), &[bug, api].into());
        assert_eq!(changed.object().updated_at(), NOW);

        let [
            EventData::TaskUpdated(_),
            EventData::TaskLabelsChanged(change),
        ] = changed.events()
        else {
            panic!("the content comes first, and then the labels");
        };

        assert_eq!(
            change,
            &TaskLabelsChanged {
                of: TaskOfLane {
                    task: before.task.id(),
                    lane: LANE
                },
                labels: Replaced {
                    old: [bug, ui].into(),
                    new: [bug, api].into(),
                },
            }
        );
    }

    #[test]
    fn a_label_that_the_task_has_or_does_not_have_already_changes_nothing() {
        let mut before = saved();
        let mut labels = [
            label(30, Scope::Workspace, "bug"),
            label(31, Scope::Lane(LANE), "ui"),
        ];

        before.task.0.labels = [labels[0].id()].into();

        for _ in 0..2 {
            let update = TaskUpdate {
                add_labels: vec![label_named("BUG")],
                remove_labels: vec![label_named("ui")],
                ..TaskUpdate::default()
            };
            let changed = before
                .update(
                    VERSION,
                    update,
                    Origin::Internal,
                    &labels,
                    OpenSubTasks::default(),
                    NOW,
                )
                .unwrap();

            assert_eq!(changed.object(), &before.task);
            assert_eq!(changed.events(), []);

            // An archived label stays on the task, so the result is the same.
            labels = labels.map(|label| label.archive().object().clone());
        }
    }

    #[test]
    fn a_task_cannot_get_an_archived_label_or_one_of_a_different_lane() {
        let other = LaneId::new(Uuid::from_u128(4));
        let archived = label(30, Scope::Workspace, "Old")
            .archive()
            .object()
            .clone();
        let elsewhere = label(31, Scope::Lane(other), "bug");
        let labels = [archived.clone(), elsewhere.clone()];
        let unknown = |choice: LabelChoice| (choice.clone(), LabelError::Unknown(choice));

        for (choice, error) in [
            (
                label_named("old"),
                LabelError::Archived(archived.name().clone()),
            ),
            unknown(label_named("bug")),
            unknown(LabelChoice::Id(elsewhere.id())),
            unknown(label_named("missing")),
        ] {
            assert_eq!(
                saved().update(
                    VERSION,
                    adds(choice),
                    Origin::Internal,
                    &labels,
                    OpenSubTasks::default(),
                    NOW
                ),
                Err(error.into())
            );
        }

        assert!(matches!(
            saved().update(
                EventNumber::new(39),
                adds(label_named("missing")),
                Origin::Internal,
                &labels,
                OpenSubTasks::default(),
                NOW
            ),
            Err(UpdateTaskError::VersionConflict(_))
        ));
    }

    #[test]
    fn an_archived_label_can_go_from_an_old_task() {
        let mut before = saved();
        let archived = label(30, Scope::Workspace, "old")
            .archive()
            .object()
            .clone();

        before.task.0.labels = [archived.id()].into();

        let update = TaskUpdate {
            remove_labels: vec![label_named("old")],
            ..TaskUpdate::default()
        };
        let changed = before
            .update(
                VERSION,
                update,
                Origin::Internal,
                from_ref(&archived),
                OpenSubTasks::default(),
                NOW,
            )
            .unwrap();

        assert_eq!(changed.object().labels(), &BTreeSet::new());
        assert_eq!(changed.events().len(), 1);
    }
}
