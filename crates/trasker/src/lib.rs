//! The client: the command line, the listener and the client configuration.

mod arguments;
mod commands;
mod configuration;
mod configuration_file;
mod connection;
mod directory;
mod error;
mod output;
mod prompt;
mod secret_file;
mod selection;
mod text_argument;
mod time;
mod transfer;

use std::{env, ffi::OsString, process::ExitCode};

use clap::{Parser, error::ErrorKind};

use arguments::Arguments;
use error::ClientError;
use output::{Output, print_text};

/// Runs the command in the arguments of the program.
pub fn main() -> ExitCode {
    let words: Vec<OsString> = env::args_os().collect();
    let arguments = match Arguments::try_parse_from(&words) {
        Ok(arguments) => arguments,
        Err(error) => return stop_at_arguments(&error, Output::new(asks_for_json(&words))),
    };
    let output = Output::new(arguments.common.json);

    match commands::run(arguments, output) {
        Ok(completion) => completion.into(),
        Err(error) => output.error(&error),
    }
}

/// Handles a wrong argument, and also `--help` and `--version`.
fn stop_at_arguments(error: &clap::Error, output: Output) -> ExitCode {
    let text = error.render().to_string();

    if matches!(
        error.kind(),
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
    ) {
        return match print_text(&text) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => output.error(&error),
        };
    }

    let message = text.strip_prefix("error: ").unwrap_or(&text).trim_end();

    output.error(&ClientError::Argument(message.to_owned()))
}

/// Looks for `--json` in the arguments that the parser could not read.
fn asks_for_json(words: &[OsString]) -> bool {
    words
        .iter()
        .take_while(|word| *word != "--")
        .any(|word| word == "--json")
}
