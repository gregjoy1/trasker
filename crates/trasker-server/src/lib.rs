//! The server: the socket, the HTTP API, tokens and event delivery.

mod arguments;
mod configuration;
mod files;
mod init;

use std::{
    error::Error,
    io::{self, Write},
    process::ExitCode,
};

use clap::Parser;

use arguments::{Arguments, Command};

const FAILED: u8 = 1;
const WRONG_COMMAND: u8 = 2;

/// Runs the command in the arguments of the program.
pub fn main() -> ExitCode {
    let result = match Arguments::parse().command {
        Command::Init(arguments) => init::run(arguments),
    };

    let Err(error) = result else {
        return ExitCode::SUCCESS;
    };

    // Nothing more is possible if standard error is closed.
    writeln!(io::stderr(), "error: {}", with_causes(&error)).ok();

    ExitCode::from(if error.is_wrong_command() {
        WRONG_COMMAND
    } else {
        FAILED
    })
}

fn with_causes(error: &dyn Error) -> String {
    let mut message = error.to_string();
    let mut cause = error.source();

    while let Some(error) = cause {
        message.push_str(": ");
        message.push_str(&error.to_string());
        cause = error.source();
    }

    message
}
