//! The tests that need both real programs.
#![expect(
    clippy::unwrap_used,
    reason = "clippy permits it only in a test itself"
)]

use std::path::{Path, PathBuf};

#[expect(
    dead_code,
    reason = "the tests of the server use the parts that no test here uses yet"
)]
#[path = "../../../trasker-server/tests/suite/home.rs"]
mod home;

#[path = "../../../trasker-operations/tests/suite/takes.rs"]
mod takes;

mod actor;
mod artifact;
mod assignment;
mod attach;
mod client;
mod client_home;
mod comment;
mod email;
mod event;
mod file;
mod grant;
mod guide;
mod init;
mod kill;
mod label;
mod lane;
mod lost_reply;
mod move_lane;
mod next;
mod project;
mod question;
mod relation;
mod sample;
mod search;
mod shared_repository;
mod status;
mod story;
mod sub_tasks;
mod summary;
mod task;
mod task_change;
mod task_filter;
mod task_metadata;
mod token;
mod workspace;

/// `home` finds the server with this function. Cargo gives a test only the path
/// of the programs of its own crate.
fn server_program() -> PathBuf {
    let program = Path::new(env!("CARGO_BIN_EXE_trasker")).with_file_name("trasker-server");

    assert!(
        program.is_file(),
        "{} is missing. Build both programs with: cargo test --workspace",
        program.display()
    );

    program
}
