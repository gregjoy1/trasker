use std::{
    error::Error,
    io::{self, Write},
};

/// The server log is standard error. `start` sends it to a file.
pub(crate) fn log(message: &str) {
    // The server continues if no one can read its log.
    writeln!(io::stderr(), "{message}").ok();
}

/// The message of an error, followed by the message of each cause.
pub(crate) fn with_causes(error: &dyn Error) -> String {
    let mut message = error.to_string();
    let mut cause = error.source();

    while let Some(error) = cause {
        message.push_str(": ");
        message.push_str(&error.to_string());
        cause = error.source();
    }

    message
}
