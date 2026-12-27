//! Lanes and their statuses.

mod lane;
mod status;

pub use lane::{Lane, LaneKey, LaneKeyError, LaneKeyTaken, NewLane, StoredLane};
pub use status::{DEFAULT_STATUS_COUNT, Status, StatusChoice, StatusType, StoredStatus};
