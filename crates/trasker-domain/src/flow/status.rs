use crate::{Changed, LaneId, Name, StatusId, events::EventData};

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

impl StatusChoice {
    /// Finds the status among the statuses of a lane.
    #[must_use]
    pub fn find<'a>(&self, statuses: &'a [Status]) -> Option<&'a Status> {
        statuses
            .iter()
            .filter(|status| match self {
                Self::Id(id) => status.id() == *id,
                Self::Name(name) => status.name().is_same_name(name),
                Self::Type(status_type) => status.status_type() == *status_type,
            })
            .min_by_key(|status| status.position())
    }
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
                });

                Changed::new(status.clone(), EventData::StatusCreated(status))
            })
            .collect()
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_statuses_obey_the_text_rules() {
        for (name, _) in DEFAULT_STATUSES {
            assert_eq!(Name::new(name), Ok(Name::fixed(name)));
        }
    }
}
