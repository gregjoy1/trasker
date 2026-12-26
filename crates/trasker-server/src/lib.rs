//! The server: the socket, the HTTP API, tokens and event delivery.

mod arguments;
mod configuration;
mod files;
mod http;
mod init;
mod list;
mod process;

use std::{
    error::Error,
    io::{self, Write},
    process::ExitCode,
};

use clap::Parser;
use thiserror::Error;

use arguments::{Arguments, Command};
use configuration::ConfigurationError;
use init::InitError;
use list::ListError;
use process::{RunError, StartError, StopError};

const FAILED: u8 = 1;
const WRONG_COMMAND: u8 = 2;

/// Runs the command in the arguments of the program.
pub fn main() -> ExitCode {
    let Err(error) = run(Arguments::parse().command) else {
        return ExitCode::SUCCESS;
    };

    // Nothing more is possible if standard error is closed.
    writeln!(io::stderr(), "error: {}", with_causes(&error)).ok();

    error.exit_code()
}

fn run(command: Command) -> Result<(), CommandError> {
    match command {
        Command::Init(arguments) => init::run(arguments)?,
        Command::Start(arguments) => process::start(arguments)?,
        Command::Run(arguments) => process::run(arguments)?,
        Command::Stop(arguments) => process::stop(arguments)?,
        Command::List => list::list()?,
    }

    Ok(())
}

#[derive(Debug, Error)]
enum CommandError {
    #[error(transparent)]
    Init(#[from] InitError),
    #[error(transparent)]
    Start(#[from] StartError),
    #[error(transparent)]
    Run(#[from] RunError),
    #[error(transparent)]
    Stop(#[from] StopError),
    #[error(transparent)]
    List(#[from] ListError),
}

impl CommandError {
    fn exit_code(&self) -> ExitCode {
        match self {
            Self::Init(error) if error.is_wrong_command() => WRONG_COMMAND.into(),
            Self::Start(StartError::Configuration(ConfigurationError::WorkspaceName(_)))
            | Self::Run(RunError::Configuration(ConfigurationError::WorkspaceName(_)))
            | Self::Stop(StopError::Configuration(ConfigurationError::WorkspaceName(_))) => {
                WRONG_COMMAND.into()
            }
            Self::Run(error) => error.exit_code().unwrap_or(FAILED.into()),
            _ => FAILED.into(),
        }
    }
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
