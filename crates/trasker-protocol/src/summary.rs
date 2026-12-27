use serde::{Deserialize, Serialize};

use crate::{Call, CommentedTask, Event, Operation, QuestionRow, TaskRow, choice::choices};

/// Reads what waits for the caller, the held tasks and the recent changes. All
/// parts show one state of the store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ShowSummary {
    /// Hides the questions that other sessions of the caller asked, and the tasks
    /// that other workers hold.
    pub session: Option<String>,
}

impl Call for ShowSummary {
    const OPERATION: Operation = Operation::SummaryShow;

    type Response = Summary;
}

/// What an actor must know when it starts to work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    /// What waits for the caller.
    pub attention: Attention,
    /// The tasks that workers hold. The longest hold is first.
    pub held_tasks: SummaryPart<TaskRow>,
    /// The newest events are first.
    pub recent_changes: SummaryPart<RecentChange>,
}

/// The groups of the attention list, in their order. In each one, the longest
/// wait is first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attention {
    /// The open questions where it is the turn of the caller.
    pub questions: SummaryPart<AttentionRow<QuestionRow>>,
    /// The ready tasks that are reserved for the caller.
    pub reserved_tasks: SummaryPart<AttentionRow<TaskRow>>,
    /// The tasks of the type `review` that are assigned to the caller, and that no
    /// one holds.
    pub reviews: SummaryPart<AttentionRow<TaskRow>>,
}

/// The first rows of a list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummaryPart<T> {
    /// The rows.
    pub items: Vec<T>,
    /// The command that lists all rows. It is empty if there are no others.
    pub more: Option<String>,
}

/// An object that waits for the caller.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttentionRow<T> {
    /// The object.
    #[serde(flatten)]
    pub object: T,
    /// Why it waits for the caller.
    pub reason: AttentionReason,
    /// When the wait started, in UTC.
    pub waiting_since: String,
    /// The command that resolves the row. It has no common flags, such as `--as`.
    pub command: String,
}

/// An event, with the names that a person needs to know it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentChange {
    /// The event.
    #[serde(flatten)]
    pub event: Event,
    /// The handle of the actor that caused it.
    pub actor_handle: String,
    /// The task that changed, or whose comment, question or artifact changed.
    pub task: Option<CommentedTask>,
}

choices! {
    /// Why an object waits for an actor.
    AttentionReason {
        /// A different actor wrote last.
        YourTurn = "your_turn",
        /// Only the caller can take the task, and it is ready.
        ReservedForYou = "reserved_for_you",
        /// The caller must review the task.
        ReviewAssignedToYou = "review_assigned_to_you",
    }
}
