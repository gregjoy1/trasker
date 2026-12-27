//! The tests of the operations and of the store.
//!
//! They are one program, so the helpers in `common` have no unused parts.
#![expect(
    clippy::unwrap_used,
    reason = "clippy permits it only in a test itself"
)]

mod access_workspace;
mod common;
mod events_list;
mod flow_lane;
mod pages;
mod repeat;
mod store_contract;
mod store_sqlite;
mod work_assignment;
mod work_label;
mod work_mention;
mod work_metadata;
mod work_relation;
mod work_sub_tasks;
mod work_task;
mod work_task_change;
mod work_task_label;
