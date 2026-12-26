//! The tests that run the real `trasker-server`.
#![expect(
    clippy::unwrap_used,
    reason = "clippy permits it only in a test itself"
)]

mod home;
mod init;
