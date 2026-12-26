//! The process of the server: how it runs, starts and stops.

mod client;
mod run;
mod start;
mod stop;

pub(crate) use run::{RunError, run};
pub(crate) use start::{StartError, start};
pub(crate) use stop::{StopError, stop};

use std::{process::ExitCode, time::Duration};

/// The exit code of `run` if a different process uses the store. `start` then
/// waits for the server that won.
const STORE_IN_USE: u8 = 3;

/// The time between two checks of a different process.
const CHECK_INTERVAL: Duration = Duration::from_millis(20);

impl RunError {
    pub(crate) fn exit_code(&self) -> Option<ExitCode> {
        matches!(self, Self::StoreInUse).then(|| STORE_IN_USE.into())
    }
}
