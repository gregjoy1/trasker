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

use home::Home;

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

#[test]
fn these_tests_can_start_a_server() {
    let home = Home::new();

    home.init("personal");

    assert!(home.serve("personal").is_ready());
}
