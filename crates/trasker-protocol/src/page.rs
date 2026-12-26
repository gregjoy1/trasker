use serde::{Deserialize, Serialize};

/// The number of rows in a page, if the caller does not ask for a different one.
pub const USUAL_PAGE_ROWS: u32 = 50;

/// The maximum number of rows that a caller can ask for.
pub const MAX_PAGE_ROWS: u32 = 200;

/// The part of a request that each list has.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PageRequest {
    /// The number of rows, from 1 to `MAX_PAGE_ROWS`.
    pub limit: Option<u32>,
    /// The `next_cursor` of the page before this one.
    pub after: Option<String>,
}

/// The reply of each list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page<T> {
    /// The rows.
    pub items: Vec<T>,
    /// Gets the next page. It is empty on the last page.
    pub next_cursor: Option<String>,
}
