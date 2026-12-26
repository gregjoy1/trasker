//! Tasks, relations and labels.

mod assignment;
mod label;
mod metadata;
mod task;
mod task_change;
mod task_key;

pub use assignment::{
    AssignError, Assignment, Hold, HolderCheck, HolderCheckError, ReleaseReason, TakeError,
};
pub use label::{
    Label, LabelChoice, LabelError, LabelNameTaken, LabelUpdate, NewLabel, StoredLabel,
};
pub use metadata::{
    Metadata, MetadataChanged, MetadataFull, MetadataKey, MetadataKeyError, MetadataUpdate,
    MetadataValue, MetadataValueError, MetadataValueRef, SetMetadataError,
};
pub use task::{
    CreateTaskError, ExternalRef, NewTask, Priority, SavedTask, StatusUnknown, StoredTask, Task,
    TaskPlace, Title,
};
use task_change::replace;
pub use task_change::{Edit, SetStatusError, TaskUpdate, UpdateTaskError, VersionConflict};
pub use task_key::{TaskKey, TaskKeyError, TaskNumber};
