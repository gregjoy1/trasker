//! The tests that run the real `trasker-server`.
#![expect(
    clippy::unwrap_used,
    reason = "clippy permits it only in a test itself"
)]

use std::path::PathBuf;

mod api;
mod file;
mod home;
mod init;
mod lost_client;
mod process;
mod sample;

/// `home` finds the program with this function.
fn server_program() -> PathBuf {
    env!("CARGO_BIN_EXE_trasker-server").into()
}
