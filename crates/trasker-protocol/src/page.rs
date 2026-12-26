use serde::{Deserialize, Serialize};

/// The reply of each list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page<T> {
    /// The rows.
    pub items: Vec<T>,
    /// Gets the next page. It is empty on the last page.
    pub next_cursor: Option<String>,
}
