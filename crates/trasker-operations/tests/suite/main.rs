//! The tests of the operations and of the store.
//!
//! They are one program, so the helpers in `common` have no unused parts.
#![expect(
    clippy::unwrap_used,
    reason = "clippy permits it only in a test itself"
)]

mod access_actor;
mod access_grant;
mod access_hidden;
mod access_last_admin;
mod access_table;
mod access_texts;
mod access_token;
mod access_workspace;
mod artifact_store_contract;
mod collaboration_artifact;
mod collaboration_attach;
mod collaboration_clean_up;
mod collaboration_comment;
mod collaboration_file;
mod collaboration_mention;
mod collaboration_question;
mod common;
mod events_list;
mod flow_lane;
mod flow_lane_change;
mod flow_status;
mod history;
mod pages;
mod planning_project;
mod random;
mod random_commands;
mod repeat;
mod search;
mod send;
mod size;
mod store_contract;
mod store_sqlite;
mod summary;
mod takes;
mod work_assignment;
mod work_deactivated;
mod work_filter;
mod work_label;
mod work_mention;
mod work_metadata;
mod work_move_lane;
mod work_next;
mod work_project;
mod work_relation;
mod work_sub_tasks;
mod work_task;
mod work_task_change;
mod work_task_label;
mod wrong_store;
