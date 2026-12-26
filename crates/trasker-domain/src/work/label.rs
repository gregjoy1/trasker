use crate::{Changed, LabelId, Name, Summary, events::EventData};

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

/// A word that classifies tasks. It belongs to the workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    id: LabelId,
    name: Name,
    description: Option<Summary>,
}

impl Label {
    /// The names and descriptions of the labels that a new workspace has.
    pub fn starters() -> impl Iterator<Item = (Name, Summary)> {
        STARTER_LABELS
            .into_iter()
            .map(|(name, description)| (Name::fixed(name), Summary::fixed(description)))
    }

    /// Makes a label.
    #[must_use]
    pub fn create(id: LabelId, name: Name, description: Option<Summary>) -> Changed<Self> {
        let label = Self::from_stored(id, name, description);

        Changed::new(label.clone(), EventData::LabelCreated(label))
    }

    /// Builds a label that a store already contains.
    #[must_use]
    pub fn from_stored(id: LabelId, name: Name, description: Option<Summary>) -> Self {
        Self {
            id,
            name,
            description,
        }
    }

    /// The permanent identifier.
    #[must_use]
    pub fn id(&self) -> LabelId {
        self.id
    }

    /// The name, in the case that its creator gave.
    #[must_use]
    pub fn name(&self) -> &Name {
        &self.name
    }

    /// What the label means.
    #[must_use]
    pub fn description(&self) -> Option<&Summary> {
        self.description.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_starter_labels_obey_the_text_rules() {
        for (name, description) in Label::starters() {
            assert_eq!(Name::new(name.as_str()), Ok(name));
            assert_eq!(Summary::new(description.as_str()), Ok(description));
        }
    }
}
