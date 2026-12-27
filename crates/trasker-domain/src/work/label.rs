use std::collections::BTreeSet;

use thiserror::Error;

use super::{Edit, replace};
use crate::{
    Changed, Color, LabelId, LaneId, Name, Summary,
    access::Scope,
    events::{EventData, LabelArchiving, LabelUpdated},
};

/// The agent skills use these, and the tracker refuses an unknown label.
const STARTER_LABELS: [(&str, &str); 6] = [
    (
        "ready-for-agent",
        "An agent can do this task without a human",
    ),
    ("wayfinder:map", "The map of a feature"),
    ("wayfinder:research", "A question that needs research"),
    ("wayfinder:prototype", "A question that needs a prototype"),
    ("wayfinder:grilling", "A question for a talk with a human"),
    ("wayfinder:task", "Work that a decision needs first"),
];

/// A word that classifies tasks. It belongs to the workspace or to one lane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label(StoredLabel);

/// The values of a label, for code that loads one.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Label` describe the values")]
pub struct StoredLabel {
    pub id: LabelId,
    pub scope: Scope,
    pub name: Name,
    pub color: Option<Color>,
    pub description: Option<Summary>,
    pub is_archived: bool,
}

/// The values of a label that does not exist yet.
#[derive(Clone, Debug)]
#[expect(missing_docs, reason = "the methods of `Label` describe the values")]
pub struct NewLabel {
    pub id: LabelId,
    pub scope: Scope,
    pub name: Name,
    pub color: Option<Color>,
    pub description: Option<Summary>,
}

/// The new values of a label. It keeps each value that is `None` or `Keep`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Label` describe the values")]
pub struct LabelUpdate {
    pub name: Option<Name>,
    pub color: Edit<Color>,
    pub description: Edit<Summary>,
}

/// A different label has the name, so the name would mean two labels for one
/// task.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("the label name {0} belongs to a different label, so select another one")]
pub struct LabelNameTaken(pub Name);

/// How a caller selects a label for a task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LabelChoice {
    /// The label with this identifier.
    Id(LabelId),
    /// The label with this name, in any case.
    Name(Name),
}

/// The reason that a task does not get a label.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum LabelError {
    /// No label for tasks of the lane matches.
    #[error("no label for tasks of this lane matches the choice")]
    Unknown(LabelChoice),
    /// New data cannot use an archived label.
    #[error("the label {0} is archived")]
    Archived(Name),
    /// One request adds and removes this label, perhaps with two of its names.
    #[error("the request adds and removes the label {0}")]
    AddedAndRemoved(Name),
}

impl Label {
    /// The names and descriptions of the labels that a new workspace has.
    pub fn starters() -> impl Iterator<Item = (Name, Summary)> {
        STARTER_LABELS
            .into_iter()
            .map(|(name, description)| (Name::fixed(name), Summary::fixed(description)))
    }

    /// Makes a label. `labels` has all labels of the workspace and its lanes.
    ///
    /// # Errors
    ///
    /// Refuses a name that would mean two labels for one task.
    pub fn create(new: NewLabel, labels: &[Self]) -> Result<Changed<Self>, LabelNameTaken> {
        let NewLabel {
            id,
            scope,
            name,
            color,
            description,
        } = new;
        let label = Self(StoredLabel {
            id,
            scope,
            name,
            color,
            description,
            is_archived: false,
        });

        label.check_name(labels)?;

        Ok(Changed::new(label.clone(), EventData::LabelCreated(label)))
    }

    /// Changes the values of the label, also of an archived one. `labels` has
    /// all labels of the workspace and its lanes.
    ///
    /// # Errors
    ///
    /// Refuses a name that would mean two labels for one task.
    pub fn update(
        &self,
        update: LabelUpdate,
        labels: &[Self],
    ) -> Result<Changed<Self>, LabelNameTaken> {
        let LabelUpdate {
            name,
            color,
            description,
        } = update;
        let mut label = self.clone();
        let values = &mut label.0;
        let event = LabelUpdated {
            label: values.id,
            scope: values.scope,
            name: name.and_then(|name| replace(&mut values.name, name)),
            color: color.apply(&mut values.color),
            description: description.apply(&mut values.description),
        };

        if label == *self {
            return Ok(Changed::existing(label, []));
        }

        label.check_name(labels)?;

        Ok(Changed::existing(label, [EventData::LabelUpdated(event)]))
    }

    /// Stops new uses of the label. Old tasks keep it, and it keeps its name.
    #[must_use]
    pub fn archive(&self) -> Changed<Self> {
        self.with_archived(true, EventData::LabelArchived)
    }

    /// Permits new uses of the label again.
    #[must_use]
    pub fn restore(&self) -> Changed<Self> {
        self.with_archived(false, EventData::LabelRestored)
    }

    fn with_archived(
        &self,
        is_archived: bool,
        event: impl FnOnce(LabelArchiving) -> EventData,
    ) -> Changed<Self> {
        if self.0.is_archived == is_archived {
            return Changed::existing(self.clone(), []);
        }

        let label = Self(StoredLabel {
            is_archived,
            ..self.0.clone()
        });
        let change = LabelArchiving {
            label: label.id(),
            scope: label.scope(),
        };

        Changed::existing(label, [event(change)])
    }

    /// An archived label keeps its name, so that a restore always operates.
    fn check_name(&self, labels: &[Self]) -> Result<(), LabelNameTaken> {
        let is_taken = labels.iter().any(|other| {
            let can_meet = self.scope().covers(other.scope()) || other.scope().covers(self.scope());

            other.id() != self.id() && can_meet && other.name().is_same_name(self.name())
        });

        if is_taken {
            return Err(LabelNameTaken(self.name().clone()));
        }

        Ok(())
    }

    /// Builds a label that a store already contains.
    #[must_use]
    pub fn from_stored(stored: StoredLabel) -> Self {
        Self(stored)
    }

    /// The permanent identifier.
    #[must_use]
    pub fn id(&self) -> LabelId {
        self.0.id
    }

    /// The part of the workspace whose tasks can have the label.
    #[must_use]
    pub fn scope(&self) -> Scope {
        self.0.scope
    }

    /// The name, in the case that the caller gave.
    #[must_use]
    pub fn name(&self) -> &Name {
        &self.0.name
    }

    /// The color for display.
    #[must_use]
    pub fn color(&self) -> Option<&Color> {
        self.0.color.as_ref()
    }

    /// What the label means.
    #[must_use]
    pub fn description(&self) -> Option<&Summary> {
        self.0.description.as_ref()
    }

    /// Says if no task can get the label now.
    #[must_use]
    pub fn is_archived(&self) -> bool {
        self.0.is_archived
    }
}

impl LabelChoice {
    /// Says if the choice means this label. In all lanes, a name can mean many.
    #[must_use]
    pub fn names(&self, label: &Label) -> bool {
        match self {
            Self::Id(id) => label.id() == *id,
            Self::Name(name) => label.name().is_same_name(name),
        }
    }

    /// Gives a label to a task of the lane. `labels` has all labels that the
    /// caller can use. An archived label stays on a task that has it.
    pub(super) fn add_to(
        &self,
        task_labels: &mut BTreeSet<LabelId>,
        lane: LaneId,
        labels: &[Label],
    ) -> Result<LabelId, LabelError> {
        let label = self.find(lane, labels)?;

        if label.is_archived() && !task_labels.contains(&label.id()) {
            return Err(LabelError::Archived(label.name().clone()));
        }

        task_labels.insert(label.id());

        Ok(label.id())
    }

    /// Takes a label from a task of the lane. The task can be without it, but
    /// the same request cannot add it.
    pub(super) fn remove_from(
        &self,
        task_labels: &mut BTreeSet<LabelId>,
        added: &BTreeSet<LabelId>,
        lane: LaneId,
        labels: &[Label],
    ) -> Result<(), LabelError> {
        let label = self.find(lane, labels)?;

        if added.contains(&label.id()) {
            return Err(LabelError::AddedAndRemoved(label.name().clone()));
        }

        task_labels.remove(&label.id());

        Ok(())
    }

    /// Finds the label among those that a task of the lane can have. A label of
    /// a different lane is unknown there.
    fn find<'a>(&self, lane: LaneId, labels: &'a [Label]) -> Result<&'a Label, LabelError> {
        labels
            .iter()
            .filter(|label| label.scope().covers(Scope::Lane(lane)))
            .find(|label| self.names(label))
            .ok_or_else(|| LabelError::Unknown(self.clone()))
    }
}

#[cfg(test)]
mod tests {
    use std::slice::from_ref;

    use uuid::Uuid;

    use super::*;
    use crate::events::Replaced;

    const ENG: Scope = Scope::Lane(LaneId::new(Uuid::from_u128(1)));
    const OPS: Scope = Scope::Lane(LaneId::new(Uuid::from_u128(2)));

    fn new(id: u128, scope: Scope, name: &str) -> NewLabel {
        NewLabel {
            id: LabelId::new(Uuid::from_u128(id)),
            scope,
            name: Name::new(name).unwrap(),
            color: None,
            description: None,
        }
    }

    fn label(id: u128, scope: Scope, name: &str) -> Label {
        Label::create(new(id, scope, name), &[])
            .unwrap()
            .object()
            .clone()
    }

    fn renamed(name: &str) -> LabelUpdate {
        LabelUpdate {
            name: Some(Name::new(name).unwrap()),
            ..LabelUpdate::default()
        }
    }

    #[test]
    fn the_starter_labels_obey_the_text_rules() {
        for (name, description) in Label::starters() {
            assert_eq!(Name::new(name.as_str()), Ok(name));
            assert_eq!(Summary::new(description.as_str()), Ok(description));
        }
    }

    /// Two labels can have one name only if no task can have both.
    #[test]
    fn a_name_means_one_label_for_each_task() {
        for (existing, scope, is_free) in [
            (Scope::Workspace, Scope::Workspace, false),
            (Scope::Workspace, ENG, false),
            (ENG, Scope::Workspace, false),
            (ENG, ENG, false),
            (ENG, OPS, true),
        ] {
            let existing = label(10, existing, "Bug");
            let archived = existing.archive().object().clone();

            for labels in [[existing], [archived]] {
                for name in ["Bug", "bUG"] {
                    let created = Label::create(new(11, scope, name), &labels);
                    let updated = label(11, scope, "ui").update(renamed(name), &labels);

                    assert_eq!(created.is_ok(), is_free, "{labels:?} {scope:?}");
                    assert_eq!(updated.is_ok(), is_free, "{labels:?} {scope:?}");
                }
            }
        }
    }

    #[test]
    fn a_label_can_change_the_case_of_its_own_name() {
        let bug = label(10, ENG, "bug");
        let changed = bug.update(renamed("Bug"), from_ref(&bug)).unwrap();

        assert_eq!(changed.object().name().as_str(), "Bug");
        assert_eq!(
            changed.events(),
            [EventData::LabelUpdated(LabelUpdated {
                label: bug.id(),
                scope: ENG,
                name: Some(Replaced {
                    old: Name::new("bug").unwrap(),
                    new: Name::new("Bug").unwrap(),
                }),
                color: None,
                description: None,
            })]
        );
    }

    #[test]
    fn a_change_to_the_same_values_has_no_event() {
        let bug = label(10, ENG, "bug");
        let archived = bug.archive().object().clone();

        assert_eq!(bug.update(renamed("bug"), &[]).unwrap().events(), []);
        assert_eq!(bug.restore().events(), []);
        assert_eq!(archived.archive().events(), []);
        assert_eq!(archived.restore().object(), &bug);
    }
}
