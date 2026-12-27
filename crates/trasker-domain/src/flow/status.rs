use std::collections::BTreeSet;

use thiserror::Error;

use crate::{
    Changed, Color, LaneId, Name, StatusId, Summary,
    events::{EventData, StatusArchiving, StatusUpdated},
    work::{Edit, replace},
};

/// The number of statuses that a new lane has.
pub const DEFAULT_STATUS_COUNT: usize = DEFAULT_STATUSES.len();

/// The statuses of a new lane, by position.
const DEFAULT_STATUSES: [(&str, StatusType); 7] = [
    ("Triage", StatusType::Triage),
    ("Backlog", StatusType::Backlog),
    ("Todo", StatusType::Todo),
    ("In Progress", StatusType::Active),
    ("In Review", StatusType::Review),
    ("Done", StatusType::Done),
    ("Canceled", StatusType::Canceled),
];

/// The place of Todo in `DEFAULT_STATUSES`. Agents find new tasks there
/// immediately.
pub(super) const FIRST_DEFAULT: usize = 2;

/// The meaning of a status. All rules use it, and never the name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StatusType {
    /// New, and not reviewed.
    Triage,
    /// Accepted, but not planned.
    Backlog,
    /// Planned, and waits for an actor.
    Todo,
    /// In work.
    Active,
    /// Ready, and waits for a check by a different actor.
    Review,
    /// Completed.
    Done,
    /// Stopped, declined or duplicate.
    Canceled,
}

impl StatusType {
    /// Every type, in the order of the usual workflow.
    pub const ALL: [Self; 7] = [
        Self::Triage,
        Self::Backlog,
        Self::Todo,
        Self::Active,
        Self::Review,
        Self::Done,
        Self::Canceled,
    ];

    /// Says if a task with this type is closed. Each other task is open.
    #[must_use]
    pub fn is_closed(self) -> bool {
        match self {
            Self::Done | Self::Canceled => true,
            Self::Triage | Self::Backlog | Self::Todo | Self::Active | Self::Review => false,
        }
    }
}

/// How a caller selects a status of a lane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatusChoice {
    /// The status with this identifier.
    Id(StatusId),
    /// The status with this name, in any case.
    Name(Name),
    /// The first status of this type, by position.
    Type(StatusType),
}

/// The reason that nothing new can use the selected status.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum StatusError {
    /// The lane has no status that the choice selects. For `None`, the default
    /// status is missing.
    #[error("the lane does not have the selected status")]
    Unknown(Option<StatusChoice>),
    /// New data cannot use an archived status.
    #[error("the status {0} is archived")]
    Archived(Name),
}

impl StatusChoice {
    /// Finds the status among the statuses of a lane. A name or an identifier
    /// also finds an archived one, because old tasks keep it. A type never does.
    #[must_use]
    pub fn find<'a>(&self, statuses: &'a [Status]) -> Option<&'a Status> {
        statuses
            .iter()
            .filter(|status| match self {
                Self::Id(id) => status.id() == *id,
                Self::Name(name) => status.name().is_same_name(name),
                Self::Type(status_type) => {
                    status.status_type() == *status_type && !status.is_archived()
                }
            })
            .min_by_key(|status| status.position())
    }

    /// Finds the status for new data, such as the new status of a task.
    ///
    /// # Errors
    ///
    /// Refuses a status that the lane does not have, and an archived one.
    pub fn select<'a>(
        &self,
        lane: LaneId,
        statuses: &'a [Status],
    ) -> Result<&'a Status, StatusError> {
        let status = self
            .find(statuses)
            .filter(|status| status.lane() == lane)
            .ok_or_else(|| StatusError::Unknown(Some(self.clone())))?;

        if status.is_archived() {
            return Err(StatusError::Archived(status.name().clone()));
        }

        Ok(status)
    }
}

/// A different status of the lane has the name.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("the status name {0} belongs to a different status of the lane, so select another one")]
pub struct StatusNameTaken(pub Name);

/// The reason that a status does not become archived.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ArchiveStatusError {
    /// New tasks of the lane get this status.
    #[error("the status {0} is the default status of its lane")]
    Default(Name),
    /// The lane would have no status of a type that it needs.
    #[error("the status {name} is the last one of the lane with the type {status_type:?}")]
    #[expect(missing_docs, reason = "the names say which value it is")]
    LastOfType { name: Name, status_type: StatusType },
    /// Tasks still wait or are in work there.
    #[error("the status {name} has {open_tasks} open tasks")]
    #[expect(missing_docs, reason = "the names say which value it is")]
    InUse { name: Name, open_tasks: u32 },
}

/// The reason that the statuses of a lane do not get a new order.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ReorderError {
    /// The order names a status that has no place in it.
    #[error(transparent)]
    Status(#[from] StatusError),
    /// The order names this status two times, perhaps with two of its names.
    #[error("the order has the status {0} two times")]
    Repeated(Name),
    /// The order lacks these statuses, so it does not say where they go.
    #[error("the order does not have all statuses of the lane")]
    Missing(Vec<Name>),
}

/// A step in the workflow of one lane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status(StoredStatus);

/// The values of a status, for code that loads one.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Status` describe the values")]
pub struct StoredStatus {
    pub id: StatusId,
    pub lane: LaneId,
    pub name: Name,
    pub status_type: StatusType,
    pub position: u32,
    pub color: Option<Color>,
    pub description: Option<Summary>,
    pub is_archived: bool,
}

/// The values of a status that does not exist yet.
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the methods of `Status` describe the values")]
pub struct NewStatus {
    pub id: StatusId,
    pub lane: LaneId,
    pub name: Name,
    pub status_type: StatusType,
    pub color: Option<Color>,
    pub description: Option<Summary>,
}

/// The new values of a status. It keeps each value that is `None` or `Keep`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Status` describe the values")]
pub struct StatusUpdate {
    pub name: Option<Name>,
    pub color: Edit<Color>,
    pub description: Edit<Summary>,
}

impl Status {
    /// Makes the statuses of a new lane, by position.
    pub(super) fn create_defaults(
        lane: LaneId,
        ids: [StatusId; DEFAULT_STATUS_COUNT],
    ) -> Vec<Changed<Self>> {
        ids.into_iter()
            .zip(DEFAULT_STATUSES)
            .zip(1..)
            .map(|((id, (name, status_type)), position)| {
                let status = Self(StoredStatus {
                    id,
                    lane,
                    name: Name::fixed(name),
                    status_type,
                    position,
                    color: None,
                    description: None,
                    is_archived: false,
                });

                Changed::new(status.clone(), EventData::StatusCreated(status))
            })
            .collect()
    }

    /// Makes a status after all others of its lane. `statuses` has these others,
    /// also the archived ones.
    ///
    /// # Errors
    ///
    /// Refuses a name that a different status of the lane has.
    pub fn create(new: NewStatus, statuses: &[Self]) -> Result<Changed<Self>, StatusNameTaken> {
        let NewStatus {
            id,
            lane,
            name,
            status_type,
            color,
            description,
        } = new;
        let last = statuses.iter().map(Self::position).max();
        let status = Self(StoredStatus {
            id,
            lane,
            name,
            status_type,
            position: last.map_or(1, |last| last.saturating_add(1)),
            color,
            description,
            is_archived: false,
        });

        status.check_name(statuses)?;

        Ok(Changed::new(
            status.clone(),
            EventData::StatusCreated(status),
        ))
    }

    /// Changes the values of the status, also of an archived one. `statuses` has
    /// all statuses of the lane. The type never changes.
    ///
    /// # Errors
    ///
    /// Refuses a name that a different status of the lane has.
    pub fn update(
        &self,
        update: StatusUpdate,
        statuses: &[Self],
    ) -> Result<Changed<Self>, StatusNameTaken> {
        let StatusUpdate {
            name,
            color,
            description,
        } = update;
        let mut status = self.clone();
        let values = &mut status.0;
        let event = StatusUpdated {
            status: values.id,
            lane: values.lane,
            name: name.and_then(|name| replace(&mut values.name, name)),
            color: color.apply(&mut values.color),
            description: description.apply(&mut values.description),
            position: None,
        };

        if status == *self {
            return Ok(Changed::existing(status, []));
        }

        status.check_name(statuses)?;

        Ok(Changed::existing(status, [EventData::StatusUpdated(event)]))
    }

    /// Gives all statuses of a lane new positions. `order` names each one that
    /// is not archived. The archived ones come after them, in their old order.
    /// Only a status with a different position has an event.
    ///
    /// # Errors
    ///
    /// Refuses an order that does not have each of these statuses exactly one
    /// time. Otherwise a caller would move a status that it did not see.
    pub fn reorder(
        lane: LaneId,
        order: &[StatusChoice],
        statuses: &[Self],
    ) -> Result<Vec<Changed<Self>>, ReorderError> {
        let mut named = BTreeSet::new();
        let mut ordered = Vec::new();

        for choice in order {
            let status = choice.select(lane, statuses)?;

            if !named.insert(status.id()) {
                return Err(ReorderError::Repeated(status.name().clone()));
            }

            ordered.push(status);
        }

        let mut others: Vec<_> = statuses
            .iter()
            .filter(|status| !named.contains(&status.id()))
            .collect();
        let missing: Vec<_> = others
            .iter()
            .filter(|status| !status.is_archived())
            .map(|status| status.name().clone())
            .collect();

        if !missing.is_empty() {
            return Err(ReorderError::Missing(missing));
        }

        others.sort_by_key(|status| status.position());

        Ok(ordered
            .into_iter()
            .chain(others)
            .zip(1..)
            .map(|(status, position)| status.with_position(position))
            .collect())
    }

    fn with_position(&self, position: u32) -> Changed<Self> {
        let mut status = self.clone();
        let Some(position) = replace(&mut status.0.position, position) else {
            return Changed::existing(status, []);
        };
        let event = StatusUpdated {
            status: status.id(),
            lane: status.lane(),
            name: None,
            color: None,
            description: None,
            position: Some(position),
        };

        Changed::existing(status, [EventData::StatusUpdated(event)])
    }

    /// Stops new uses of the status. Closed tasks keep it, and it keeps its name.
    /// `default` is the default status of the lane, `statuses` has all its
    /// statuses, and `open_tasks` is the number of open tasks in this status.
    ///
    /// # Errors
    ///
    /// Refuses a status that the lane needs, and one with open tasks.
    pub fn archive(
        &self,
        default: StatusId,
        statuses: &[Self],
        open_tasks: u32,
    ) -> Result<Changed<Self>, ArchiveStatusError> {
        if self.is_archived() {
            return Ok(Changed::existing(self.clone(), []));
        }

        // The default status is open and never archived. Thus this also keeps the
        // last open status of the lane.
        if self.id() == default {
            return Err(ArchiveStatusError::Default(self.name().clone()));
        }

        let has_other = statuses.iter().any(|other| {
            other.id() != self.id()
                && other.status_type() == self.status_type()
                && !other.is_archived()
        });

        if self.status_type().is_closed() && !has_other {
            return Err(ArchiveStatusError::LastOfType {
                name: self.name().clone(),
                status_type: self.status_type(),
            });
        }

        if open_tasks > 0 {
            return Err(ArchiveStatusError::InUse {
                name: self.name().clone(),
                open_tasks,
            });
        }

        Ok(self.with_archived(true, EventData::StatusArchived))
    }

    /// Permits new uses of the status again.
    #[must_use]
    pub fn restore(&self) -> Changed<Self> {
        self.with_archived(false, EventData::StatusRestored)
    }

    fn with_archived(
        &self,
        is_archived: bool,
        event: impl FnOnce(StatusArchiving) -> EventData,
    ) -> Changed<Self> {
        if self.0.is_archived == is_archived {
            return Changed::existing(self.clone(), []);
        }

        let status = Self(StoredStatus {
            is_archived,
            ..self.0.clone()
        });
        let change = StatusArchiving {
            status: status.id(),
            lane: status.lane(),
        };

        Changed::existing(status, [event(change)])
    }

    /// An archived status keeps its name, so that a restore always operates.
    fn check_name(&self, statuses: &[Self]) -> Result<(), StatusNameTaken> {
        let is_taken = statuses
            .iter()
            .any(|other| other.id() != self.id() && other.name().is_same_name(self.name()));

        if is_taken {
            return Err(StatusNameTaken(self.name().clone()));
        }

        Ok(())
    }

    /// Builds a status that a store already contains.
    #[must_use]
    pub fn from_stored(stored: StoredStatus) -> Self {
        Self(stored)
    }

    /// The permanent identifier.
    #[must_use]
    pub fn id(&self) -> StatusId {
        self.0.id
    }

    /// The lane that the status belongs to.
    #[must_use]
    pub fn lane(&self) -> LaneId {
        self.0.lane
    }

    /// The name, in the words of the lane.
    #[must_use]
    pub fn name(&self) -> &Name {
        &self.0.name
    }

    /// The meaning, which cannot change.
    #[must_use]
    pub fn status_type(&self) -> StatusType {
        self.0.status_type
    }

    /// The place in the workflow. The first status has the number 1.
    #[must_use]
    pub fn position(&self) -> u32 {
        self.0.position
    }

    /// The color for display.
    #[must_use]
    pub fn color(&self) -> Option<&Color> {
        self.0.color.as_ref()
    }

    /// What the status means in this lane.
    #[must_use]
    pub fn description(&self) -> Option<&Summary> {
        self.0.description.as_ref()
    }

    /// Says if no task can get the status now.
    #[must_use]
    pub fn is_archived(&self) -> bool {
        self.0.is_archived
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    #[test]
    fn the_default_statuses_obey_the_text_rules() {
        for (name, _) in DEFAULT_STATUSES {
            assert_eq!(Name::new(name), Ok(Name::fixed(name)));
        }
    }

    const LANE: LaneId = LaneId::new(Uuid::from_u128(1));

    /// The default statuses, with the identifiers 10 to 16. Todo is the default.
    fn statuses() -> Vec<Status> {
        Status::create_defaults(LANE, [10, 11, 12, 13, 14, 15, 16].map(id))
            .iter()
            .map(|status| status.object().clone())
            .collect()
    }

    fn id(id: u128) -> StatusId {
        StatusId::new(Uuid::from_u128(id))
    }

    fn name(name: &str) -> Name {
        Name::new(name).unwrap()
    }

    fn named(text: &str) -> StatusChoice {
        StatusChoice::Name(name(text))
    }

    fn new(name: &str, status_type: StatusType) -> NewStatus {
        NewStatus {
            id: id(20),
            lane: LANE,
            name: Name::new(name).unwrap(),
            status_type,
            color: None,
            description: None,
        }
    }

    fn renamed(text: &str) -> StatusUpdate {
        StatusUpdate {
            name: Some(name(text)),
            ..StatusUpdate::default()
        }
    }

    /// Archives a status in the list.
    fn archive(statuses: &mut [Status], name: &str) {
        let status = named(name).find(statuses).unwrap();
        let archived = status.archive(id(12), statuses, 0).unwrap();
        let place = statuses
            .iter()
            .position(|status| status.id() == archived.object().id())
            .unwrap();

        statuses[place] = archived.object().clone();
    }

    #[test]
    fn a_new_status_is_the_last_one() {
        let created = Status::create(new("Execute", StatusType::Active), &statuses()).unwrap();

        assert_eq!(created.object().position(), 8);
        assert_eq!(
            created.events(),
            [EventData::StatusCreated(created.object().clone())]
        );
    }

    #[test]
    fn a_name_is_unique_in_the_lane_also_against_an_archived_status() {
        let mut statuses = statuses();
        let triage = statuses[0].clone();

        for is_archived in [false, true] {
            if is_archived {
                archive(&mut statuses, "In Review");
            }

            for taken in ["In Review", "in review"] {
                let error = StatusNameTaken(name(taken));

                assert_eq!(
                    Status::create(new(taken, StatusType::Review), &statuses),
                    Err(error.clone())
                );
                assert_eq!(triage.update(renamed(taken), &statuses), Err(error));
            }
        }

        let own = triage.update(renamed("TRIAGE"), &statuses).unwrap();

        assert_eq!(own.object().name().as_str(), "TRIAGE");
        assert_eq!(own.events().len(), 1);
        assert_eq!(
            triage
                .update(renamed("Triage"), &statuses)
                .unwrap()
                .events(),
            []
        );
    }

    #[test]
    fn an_order_gives_all_statuses_new_positions() {
        let mut statuses = statuses();

        archive(&mut statuses, "Triage");

        let order = [
            "Todo",
            "backlog",
            "In Progress",
            "In Review",
            "Canceled",
            "Done",
        ];
        let changed = Status::reorder(LANE, &order.map(named), &statuses).unwrap();
        let positions: Vec<_> = changed
            .iter()
            .map(|status| (status.object().name().as_str(), status.object().position()))
            .collect();
        let with_event: Vec<_> = changed
            .iter()
            .filter(|status| !status.events().is_empty())
            .map(|status| status.object().name().as_str())
            .collect();

        // The archived status is last.
        assert_eq!(
            positions,
            [
                ("Todo", 1),
                ("Backlog", 2),
                ("In Progress", 3),
                ("In Review", 4),
                ("Canceled", 5),
                ("Done", 6),
                ("Triage", 7),
            ]
        );
        // Backlog keeps its position.
        assert_eq!(
            with_event,
            ["Todo", "In Progress", "In Review", "Canceled", "Triage"]
        );
    }

    #[test]
    fn an_order_has_each_status_exactly_one_time() {
        let mut statuses = statuses();

        archive(&mut statuses, "Triage");

        let reorder = |order: &[&str]| {
            let order: Vec<_> = order.iter().map(|name| named(name)).collect();

            Status::reorder(LANE, &order, &statuses).unwrap_err()
        };

        assert_eq!(
            reorder(&["Done", "Canceled", "Todo", "Backlog"]),
            ReorderError::Missing(vec![name("In Progress"), name("In Review")])
        );
        assert_eq!(
            reorder(&["Todo", "Done", "todo"]),
            ReorderError::Repeated(name("Todo"))
        );
        assert_eq!(
            reorder(&["Waiting"]),
            StatusError::Unknown(Some(named("Waiting"))).into()
        );
        assert_eq!(
            reorder(&["Triage"]),
            StatusError::Archived(name("Triage")).into()
        );
    }

    #[test]
    fn a_lane_keeps_its_default_status_and_one_of_each_closed_type() {
        let mut statuses = statuses();
        let default = id(12);
        let try_archive = |statuses: &[Status], name: &str| {
            let status = named(name).find(statuses).unwrap();

            status.archive(default, statuses, 0).map(drop)
        };

        for open in ["Triage", "Backlog", "In Progress", "In Review"] {
            archive(&mut statuses, open);
        }

        // It is also the last open status.
        assert_eq!(
            try_archive(&statuses, "Todo"),
            Err(ArchiveStatusError::Default(name("Todo")))
        );

        for (last, status_type) in [
            ("Done", StatusType::Done),
            ("Canceled", StatusType::Canceled),
        ] {
            assert_eq!(
                try_archive(&statuses, last),
                Err(ArchiveStatusError::LastOfType {
                    name: name(last),
                    status_type,
                })
            );
        }

        let shipped = Status::create(new("Shipped", StatusType::Done), &statuses).unwrap();

        statuses.push(shipped.object().clone());
        archive(&mut statuses, "Done");
        assert!(
            try_archive(&statuses, "Shipped").is_err(),
            "an archived status does not count"
        );
    }

    #[test]
    fn a_status_with_open_tasks_cannot_be_archived() {
        let statuses = statuses();
        let review = &statuses[4];

        assert_eq!(
            review.archive(id(12), &statuses, 2),
            Err(ArchiveStatusError::InUse {
                name: name("In Review"),
                open_tasks: 2,
            })
        );

        let archived = review.archive(id(12), &statuses, 0).unwrap();
        let change = StatusArchiving {
            status: review.id(),
            lane: LANE,
        };

        assert_eq!(archived.events(), [EventData::StatusArchived(change)]);

        let archived = archived.object();

        assert_eq!(archived.archive(id(12), &statuses, 0).unwrap().events(), []);
        assert_eq!(archived.restore().object(), review);
        assert_eq!(
            archived.restore().events(),
            [EventData::StatusRestored(change)]
        );
        assert_eq!(review.restore().events(), []);
    }

    #[test]
    fn nothing_new_can_use_an_archived_status() {
        let mut statuses = statuses();
        let shipped = Status::create(new("Shipped", StatusType::Done), &statuses).unwrap();

        statuses.push(shipped.object().clone());
        archive(&mut statuses, "Done");

        let of_type = StatusChoice::Type(StatusType::Done);

        assert_eq!(of_type.select(LANE, &statuses), Ok(shipped.object()));

        for choice in [named("done"), StatusChoice::Id(id(15))] {
            assert_eq!(
                choice.select(LANE, &statuses),
                Err(StatusError::Archived(name("Done")))
            );
            // Old tasks keep it, so a filter must find it.
            assert_eq!(choice.find(&statuses).unwrap().id(), id(15));
        }
    }
}
