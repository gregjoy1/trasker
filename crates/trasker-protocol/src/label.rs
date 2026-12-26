use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Call, Edit, LinkedLane, Operation, Page, PageRequest};

/// Makes a label for the workspace or for one lane.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CreateLabel {
    /// The name. The case has no effect when the tracker compares names.
    pub name: String,
    /// The key or the identifier of the lane that owns the label. Without it,
    /// the workspace owns the label.
    pub lane: Option<String>,
    /// The color for display, such as `#d73a4a`.
    pub color: Option<String>,
    /// What the label means.
    pub description: Option<String>,
}

impl Call for CreateLabel {
    const OPERATION: Operation = Operation::LabelCreate;

    type Response = Label;
}

/// Lists the labels that the caller can read, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ListLabels {
    /// Selects the labels that tasks of these lanes can have: those of the lanes
    /// and those of the workspace. Without one, all labels.
    pub lane: Vec<String>,
    /// Selects the labels with this name, in any case.
    pub name: Option<String>,
    /// Adds the archived labels to the others.
    pub archived: bool,
    /// Selects the page.
    #[serde(flatten)]
    pub page: PageRequest,
}

impl Call for ListLabels {
    const OPERATION: Operation = Operation::LabelList;

    type Response = Page<Label>;
}

/// Changes the values of a label.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UpdateLabel {
    /// The identifier of the label. It is a part of the path.
    pub label: String,
    /// The new name. A label always has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The color for display, such as `#d73a4a`.
    #[serde(skip_serializing_if = "Edit::is_keep")]
    pub color: Edit<String>,
    /// What the label means.
    #[serde(skip_serializing_if = "Edit::is_keep")]
    pub description: Edit<String>,
}

impl Call for UpdateLabel {
    const OPERATION: Operation = Operation::LabelUpdate;

    type Response = Label;
}

/// Stops new uses of a label. Old tasks keep it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ArchiveLabel {
    /// The identifier of the label. It is a part of the path.
    pub label: String,
}

impl Call for ArchiveLabel {
    const OPERATION: Operation = Operation::LabelArchive;

    type Response = Label;
}

/// Permits new uses of an archived label again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RestoreLabel {
    /// The identifier of the label. It is a part of the path.
    pub label: String,
}

impl Call for RestoreLabel {
    const OPERATION: Operation = Operation::LabelRestore;

    type Response = Label;
}

/// A word that classifies tasks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Label {
    /// The permanent identifier.
    pub id: Uuid,
    /// The name, in the case that the caller gave.
    pub name: String,
    /// The lane that owns the label. It is empty for a label of the workspace.
    pub lane: Option<LinkedLane>,
    /// The color for display.
    pub color: Option<String>,
    /// What the label means.
    pub description: Option<String>,
    /// Says that no task can get the label now.
    pub archived: bool,
}

/// A label in the reply for a different object.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkedLabel {
    /// The permanent identifier.
    pub id: Uuid,
    /// The name, in the case that the caller gave.
    pub name: String,
}
