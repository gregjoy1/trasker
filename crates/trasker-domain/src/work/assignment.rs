use thiserror::Error;

use super::Task;
use crate::{
    ActorId, Changed, Name, ShortText, Timestamp,
    access::{Access, Actor, ActorState, Level, Scope},
    events::{AssignmentChange, EventData, Replaced, TaskOfLane},
};

/// Why an actor stops its work on a task, in one line.
pub type ReleaseReason = ShortText<1_000>;

/// Who must do a task. The task is held if there is a hold, and otherwise only
/// reserved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assignment {
    /// The only actor that can take the task.
    pub assignee: ActorId,
    /// The period in which one session of the assignee works on the task.
    pub hold: Option<Hold>,
}

/// The session that works on a task, and the start of its work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hold {
    /// Without a session, no one can prove that it is the same worker.
    pub session: Option<Name>,
    /// When the worker took the task.
    pub taken_at: Timestamp,
}

/// Who wants to release or assign a task, and what it read before.
#[derive(Clone, Debug)]
pub struct HolderCheck<'a> {
    /// The assignment that the caller read.
    pub expected: Option<Assignment>,
    /// The actor that sends the command.
    pub caller: ActorId,
    /// What this actor can do.
    pub access: &'a Access,
}

/// The reason that an actor does not get a task.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum TakeError {
    /// The work ended.
    #[error("the task is closed")]
    Closed,
    /// A worker has it, or the caller cannot prove that it is this worker.
    #[error("the task is held")]
    Held,
    /// Only its assignee can take it.
    #[error("the task is reserved for a different actor")]
    Reserved,
}

/// The reason that a caller cannot release or assign a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum HolderCheckError {
    /// Another command was first (R3).
    #[error("the task has a different assignee, session or start of the hold")]
    HolderChanged,
    /// The task is assigned to a different actor.
    #[error("only the assignee or an admin of the lane can do this")]
    NeedsAdmin,
}

/// The reason that a task does not get a new assignee.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[expect(missing_docs, reason = "each error describes itself")]
pub enum AssignError {
    #[error(transparent)]
    Holder(#[from] HolderCheckError),
    #[error("the task is closed")]
    Closed,
    #[error("the new assignee cannot work in the lane")]
    ActorLacksAccess,
}

impl Task {
    /// Starts a hold of the caller. The same actor and session can repeat this,
    /// and the first hold continues.
    ///
    /// # Errors
    ///
    /// Refuses a closed task, a task that a different worker holds, and a task
    /// that is reserved for a different actor.
    pub fn take(
        &self,
        caller: ActorId,
        session: Option<Name>,
        now: Timestamp,
    ) -> Result<Changed<Self>, TakeError> {
        if self.status_type().is_closed() {
            return Err(TakeError::Closed);
        }

        if let Some(Assignment { assignee, hold }) = self.assignment() {
            let is_caller = *assignee == caller;

            match hold {
                Some(hold) if is_caller && session.is_some() && hold.session == session => {
                    return Ok(Changed::existing(self.clone(), []));
                }
                Some(_) => return Err(TakeError::Held),
                None if !is_caller => return Err(TakeError::Reserved),
                None => {}
            }
        }

        let taken = Assignment {
            assignee: caller,
            hold: Some(Hold {
                session,
                taken_at: now,
            }),
        };

        Ok(self.with_assignment(Some(taken), now, EventData::TaskTaken))
    }

    /// Removes the assignee, and its hold if there is one.
    ///
    /// # Errors
    ///
    /// Refuses a caller that expected a different holder, and one that is not
    /// the assignee or an admin.
    pub fn release(
        &self,
        check: &HolderCheck<'_>,
        reason: Option<ReleaseReason>,
        now: Timestamp,
    ) -> Result<Changed<Self>, HolderCheckError> {
        self.check_holder(check)?;

        Ok(self.without_assignment(reason, now))
    }

    /// Reserves the task for an actor that has the access `assignee_access`. The
    /// hold starts when this actor takes the task, so a hold that exists ends.
    ///
    /// # Errors
    ///
    /// Refuses the same callers as `release`, a closed task, and an assignee
    /// that is not active or does not have `work`.
    pub fn assign(
        &self,
        check: &HolderCheck<'_>,
        assignee: &Actor,
        assignee_access: &Access,
        now: Timestamp,
    ) -> Result<Changed<Self>, AssignError> {
        self.check_holder(check)?;

        // A closed task is always released.
        if self.status_type().is_closed() {
            return Err(AssignError::Closed);
        }

        let can_work = assignee.state() == ActorState::Active
            && assignee_access.permits(Level::Work, Scope::Lane(self.lane()));

        if !can_work {
            return Err(AssignError::ActorLacksAccess);
        }

        let reserved = Assignment {
            assignee: assignee.id(),
            hold: None,
        };

        Ok(self.with_assignment(Some(reserved), now, EventData::TaskAssigned))
    }

    pub(super) fn check_holder(&self, check: &HolderCheck<'_>) -> Result<(), HolderCheckError> {
        let HolderCheck {
            expected,
            caller,
            access,
        } = check;

        if self.assignment() != expected.as_ref() {
            return Err(HolderCheckError::HolderChanged);
        }

        let is_permitted = self
            .assignment()
            .is_none_or(|assignment| assignment.assignee == *caller)
            || access.permits(Level::Admin, Scope::Lane(self.lane()));

        if is_permitted {
            Ok(())
        } else {
            Err(HolderCheckError::NeedsAdmin)
        }
    }

    /// Releases the task of an actor that an admin deactivates. The reason shows
    /// the deactivation to all readers of the task, also to those that cannot
    /// read the state of the actor.
    pub(crate) fn release_from_deactivated(&self, now: Timestamp) -> Changed<Self> {
        self.without_assignment(Some(ReleaseReason::fixed("assignee deactivated")), now)
    }

    pub(super) fn without_assignment(
        &self,
        reason: Option<ReleaseReason>,
        now: Timestamp,
    ) -> Changed<Self> {
        self.with_assignment(None, now, |change| EventData::TaskReleased(change, reason))
    }

    fn with_assignment(
        &self,
        new: Option<Assignment>,
        now: Timestamp,
        event: impl FnOnce(AssignmentChange) -> EventData,
    ) -> Changed<Self> {
        let mut task = self.clone();

        if task.0.assignment == new {
            return Changed::existing(task, []);
        }

        task.0.updated_at = now;

        let old = std::mem::replace(&mut task.0.assignment, new.clone());
        let change = AssignmentChange {
            of: TaskOfLane::of(&task),
            assignment: Replaced { old, new },
        };

        Changed::existing(task, [event(change)])
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use uuid::Uuid;

    use super::*;
    use crate::{
        GrantId, LaneId, StatusId, TaskId, TokenId,
        access::{ActorKind, Grant, Handle, NewToken, Origin, StoredActor, Token, WorkspaceAdmins},
        events::EventNumber,
        flow::{Status, StatusChoice, StatusType, StoredStatus},
        work::{
            Metadata, Priority, SavedTask, SetStatusError, StatusFacts, StoredTask, SubTaskChoice,
            TaskKey, Title,
        },
    };

    const LANE: LaneId = LaneId::new(Uuid::from_u128(1));
    const AGENT: ActorId = ActorId::new(Uuid::from_u128(2));
    const OTHER: ActorId = ActorId::new(Uuid::from_u128(3));
    const VERSION: EventNumber = EventNumber::new(40);
    const CREATED: Timestamp = Timestamp::from_unix_millis(5);
    const NOW: Timestamp = Timestamp::from_unix_millis(9);
    const LATER: Timestamp = Timestamp::from_unix_millis(20);

    fn task(status_type: StatusType, assignment: Option<Assignment>) -> Task {
        Task::from_stored(StoredTask {
            id: TaskId::new(Uuid::from_u128(4)),
            key: TaskKey::parse("ENG-12").unwrap(),
            title: Title::new("Fix login").unwrap(),
            description: None,
            lane: LANE,
            status: StatusId::new(Uuid::from_u128(10)),
            status_type,
            parent: None,
            project: None,
            priority: Priority::Medium,
            labels: BTreeSet::new(),
            due_at: None,
            assignment,
            origin: Origin::Internal,
            external_ref: None,
            metadata: Metadata::default(),
            created_by: OTHER,
            created_at: CREATED,
            updated_at: CREATED,
        })
    }

    fn open(assignment: Option<Assignment>) -> Task {
        task(StatusType::Active, assignment)
    }

    #[expect(clippy::unnecessary_wraps, reason = "a task has an optional value")]
    fn session(name: &str) -> Option<Name> {
        Some(Name::new(name).unwrap())
    }

    #[expect(clippy::unnecessary_wraps, reason = "a task has an optional value")]
    fn held(assignee: ActorId, session: Option<Name>) -> Option<Assignment> {
        Some(Assignment {
            assignee,
            hold: Some(Hold {
                session,
                taken_at: NOW,
            }),
        })
    }

    #[expect(clippy::unnecessary_wraps, reason = "a task has an optional value")]
    fn reserved(assignee: ActorId) -> Option<Assignment> {
        Some(Assignment {
            assignee,
            hold: None,
        })
    }

    fn access(level: Level) -> Access {
        let grant = GrantId::new(Uuid::from_u128(5));

        Access::new(vec![
            Grant::give(grant, AGENT, level, Scope::Lane(LANE))
                .object()
                .clone(),
        ])
    }

    fn actor(state: ActorState) -> Actor {
        let handle = Handle::first_agent();

        Actor::from_stored(StoredActor {
            id: AGENT,
            display_name: handle.to_name(),
            handle,
            kind: ActorKind::Agent,
            origin: Origin::Internal,
            state,
        })
    }

    /// A workspace admin that has a usable token and is not `AGENT`.
    fn other_admin() -> WorkspaceAdmins {
        let handle = Handle::new("greg").unwrap();
        let other = Actor::from_stored(StoredActor {
            id: OTHER,
            display_name: handle.to_name(),
            handle,
            kind: ActorKind::Human,
            origin: Origin::Internal,
            state: ActorState::Active,
        });
        let new = NewToken {
            id: TokenId::new(Uuid::from_u128(6)),
            name: None,
            kind: None,
            created_at: CREATED,
            expires_at: None,
        };
        let token = Token::create(new, &other).unwrap().object().clone();

        WorkspaceAdmins::new(vec![(other, token)])
    }

    #[test]
    fn a_deactivation_releases_the_tasks_of_the_actor() {
        let tasks = [reserved(AGENT), held(AGENT, session("one"))].map(open);
        let active = actor(ActorState::Active);
        let deactivated = active.deactivate(&tasks, &other_admin(), LATER).unwrap();

        assert_eq!(deactivated.released.len(), 2);

        for (task, released) in tasks.iter().zip(&deactivated.released) {
            let after = released.object();

            assert_eq!(after.assignment(), None);
            assert_eq!(after.status(), task.status());
            assert_eq!(after.updated_at(), LATER);
            assert_eq!(
                released.events(),
                [EventData::TaskReleased(
                    AssignmentChange {
                        of: TaskOfLane::of(task),
                        assignment: Replaced {
                            old: task.assignment().cloned(),
                            new: None,
                        },
                    },
                    Some(ReleaseReason::new("assignee deactivated").unwrap()),
                )]
            );
        }
    }

    #[test]
    fn a_free_or_reserved_task_gets_a_hold() {
        for before in [None, reserved(AGENT)] {
            let taken = open(before.clone())
                .take(AGENT, session("one"), NOW)
                .unwrap();
            let after = held(AGENT, session("one"));

            assert_eq!(taken.object().assignment(), after.as_ref());
            assert_eq!(taken.object().updated_at(), NOW);
            assert_eq!(
                taken.events(),
                [EventData::TaskTaken(AssignmentChange {
                    of: TaskOfLane {
                        task: taken.object().id(),
                        lane: LANE
                    },
                    assignment: Replaced {
                        old: before,
                        new: after,
                    },
                })]
            );
        }
    }

    #[test]
    fn only_the_same_actor_and_session_can_repeat_a_take() {
        let first = open(held(AGENT, session("one")));
        let repeated = first.take(AGENT, session("one"), LATER).unwrap();

        assert_eq!(repeated.object(), &first);
        assert_eq!(repeated.events(), []);

        for (before, caller, name) in [
            (held(AGENT, session("one")), AGENT, session("two")),
            (held(AGENT, session("one")), AGENT, None),
            (held(AGENT, session("one")), OTHER, session("one")),
            (held(AGENT, None), AGENT, None),
            (held(AGENT, None), AGENT, session("one")),
        ] {
            assert_eq!(open(before).take(caller, name, LATER), Err(TakeError::Held));
        }
    }

    #[test]
    fn a_closed_task_and_a_task_of_another_actor_cannot_be_taken() {
        assert_eq!(
            open(reserved(OTHER)).take(AGENT, session("one"), NOW),
            Err(TakeError::Reserved)
        );

        for closed in [StatusType::Done, StatusType::Canceled] {
            assert_eq!(
                task(closed, None).take(AGENT, session("one"), NOW),
                Err(TakeError::Closed)
            );
        }
    }

    /// The expected holder comes before the rights of the caller.
    #[test]
    fn a_change_of_the_holder_needs_the_exact_holder_that_the_caller_read() {
        let current = held(AGENT, session("one"));
        let access = access(Level::Work);

        for expected in [
            None,
            reserved(AGENT),
            held(AGENT, session("two")),
            held(AGENT, None),
            held(OTHER, session("one")),
            Some(Assignment {
                assignee: AGENT,
                hold: Some(Hold {
                    session: session("one"),
                    taken_at: LATER,
                }),
            }),
        ] {
            for caller in [AGENT, OTHER] {
                let check = HolderCheck {
                    expected: expected.clone(),
                    caller,
                    access: &access,
                };
                let task = open(current.clone());

                assert_eq!(
                    task.release(&check, None, LATER),
                    Err(HolderCheckError::HolderChanged)
                );
                assert_eq!(
                    task.assign(&check, &actor(ActorState::Active), &access, LATER),
                    Err(HolderCheckError::HolderChanged.into())
                );
            }
        }
    }

    #[test]
    fn only_the_assignee_or_an_admin_can_release_or_assign() {
        for before in [reserved(AGENT), held(AGENT, session("one"))] {
            for (caller, level, permitted) in [
                (AGENT, Level::Work, true),
                (OTHER, Level::Admin, true),
                (OTHER, Level::Work, false),
            ] {
                let access = access(level);
                let check = HolderCheck {
                    expected: before.clone(),
                    caller,
                    access: &access,
                };
                let task = open(before.clone());
                let released = task.release(&check, None, LATER);
                let refused = HolderCheckError::NeedsAdmin;

                assert_eq!(released.is_ok(), permitted);

                match task.assign(&check, &actor(ActorState::Active), &access, LATER) {
                    Ok(_) => assert!(permitted),
                    Err(error) => assert_eq!((error, permitted), (refused.into(), false)),
                }
            }
        }
    }

    #[test]
    fn a_release_removes_the_assignee_and_records_the_reason() {
        let reason = ReleaseReason::new("The tests need a phone").unwrap();
        let access = access(Level::Work);
        let before = held(AGENT, session("one"));
        let check = |expected| HolderCheck {
            expected,
            caller: AGENT,
            access: &access,
        };
        let released = open(before.clone())
            .release(&check(before.clone()), Some(reason.clone()), LATER)
            .unwrap();

        assert_eq!(released.object().assignment(), None);
        assert!(matches!(
            released.events(),
            [EventData::TaskReleased(change, Some(recorded))]
                if change.assignment == Replaced { old: before, new: None } && *recorded == reason
        ));

        let nothing = open(None)
            .release(&check(None), Some(reason), LATER)
            .unwrap();

        assert_eq!(nothing.events(), []);
    }

    #[test]
    fn an_assignment_reserves_the_task_and_ends_a_hold() {
        let access = access(Level::Work);
        let check = |expected| HolderCheck {
            expected,
            caller: AGENT,
            access: &access,
        };
        let assign = |task: &Task, state, assignee_access| {
            let expected = task.assignment().cloned();

            task.assign(&check(expected), &actor(state), assignee_access, LATER)
        };

        for (before, events) in [
            (None, 1),
            (held(AGENT, session("one")), 1),
            (reserved(AGENT), 0),
        ] {
            let assigned = assign(&open(before), ActorState::Active, &access).unwrap();

            assert_eq!(assigned.object().assignment(), reserved(AGENT).as_ref());
            assert_eq!(assigned.events().len(), events);
        }

        let task = open(None);
        let comments = self::access(Level::Comment);

        assert_eq!(
            assign(&task, ActorState::Active, &comments),
            Err(AssignError::ActorLacksAccess)
        );
        assert_eq!(
            assign(&task, ActorState::Deactivated, &access),
            Err(AssignError::ActorLacksAccess)
        );
        assert_eq!(
            assign(
                &self::task(StatusType::Done, None),
                ActorState::Active,
                &access
            ),
            Err(AssignError::Closed)
        );
    }

    fn facts() -> StatusFacts {
        StatusFacts {
            statuses: [(LANE, statuses())].into(),
            ..StatusFacts::default()
        }
    }

    fn statuses() -> Vec<Status> {
        [
            (10, StatusType::Active),
            (11, StatusType::Review),
            (12, StatusType::Done),
            (13, StatusType::Canceled),
        ]
        .map(|(id, status_type)| {
            Status::from_stored(StoredStatus {
                id: StatusId::new(Uuid::from_u128(id)),
                lane: LANE,
                name: Name::new(format!("Status {id}")).unwrap(),
                status_type,
                position: u32::try_from(id).unwrap(),
                color: None,
                description: None,
                is_archived: false,
            })
        })
        .into()
    }

    fn saved(assignment: Option<Assignment>) -> SavedTask {
        SavedTask {
            task: open(assignment),
            version: VERSION,
        }
    }

    /// A caller needs no right to release, because the work ended.
    #[test]
    fn a_task_that_closes_is_always_released() {
        for before in [reserved(OTHER), held(OTHER, session("one"))] {
            for (closed, is_released) in [
                (StatusType::Done, true),
                (StatusType::Canceled, true),
                (StatusType::Review, false),
            ] {
                let moved = saved(before.clone())
                    .set_status(
                        VERSION,
                        &StatusChoice::Type(closed),
                        SubTaskChoice::Keep,
                        facts(),
                        NOW,
                    )
                    .unwrap()
                    .task;

                assert_eq!(moved.object().assignment().is_none(), is_released);

                match moved.events() {
                    [
                        EventData::TaskStatusChanged(_),
                        EventData::TaskReleased(_, None),
                    ] => assert!(is_released),
                    [EventData::TaskStatusChanged(_)] => assert!(!is_released),
                    other => panic!("other events: {other:?}"),
                }
            }
        }
    }

    #[test]
    fn a_status_change_can_release_with_the_same_checks_as_a_release() {
        let access = access(Level::Work);
        let before = held(AGENT, session("one"));
        let set = |status_type, expected, caller, version| {
            saved(before.clone()).set_status_and_release(
                version,
                &StatusChoice::Type(status_type),
                SubTaskChoice::Keep,
                facts(),
                &HolderCheck {
                    expected,
                    caller,
                    access: &access,
                },
                NOW,
            )
        };

        // The second one already has the status, and a closed task gets only one
        // release.
        for (status_type, events) in [
            (StatusType::Review, 2),
            (StatusType::Active, 1),
            (StatusType::Done, 2),
        ] {
            let moved = set(status_type, before.clone(), AGENT, VERSION)
                .unwrap()
                .task;

            assert_eq!(moved.object().assignment(), None);
            assert_eq!(moved.events().len(), events);
            assert!(matches!(
                moved.events().last(),
                Some(EventData::TaskReleased(_, None))
            ));
        }

        assert_eq!(
            set(StatusType::Review, None, AGENT, VERSION),
            Err(HolderCheckError::HolderChanged.into())
        );
        assert_eq!(
            set(StatusType::Review, before.clone(), OTHER, VERSION),
            Err(HolderCheckError::NeedsAdmin.into())
        );
        // The version comes first.
        assert!(matches!(
            set(StatusType::Review, None, AGENT, EventNumber::new(39)),
            Err(SetStatusError::VersionConflict(_))
        ));
    }
}
