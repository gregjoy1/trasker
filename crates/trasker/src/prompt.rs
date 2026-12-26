//! Questions to a person at the terminal.

use std::io::{self, IsTerminal};

use crate::{error::ClientError, output::print_question};

/// Says if a person can answer questions.
pub(crate) fn has_terminal() -> bool {
    io::stdin().is_terminal()
}

/// Asks until there is an answer. An empty one selects the suggestion.
pub(crate) fn ask(question: &str, suggestion: Option<&str>) -> Result<String, ClientError> {
    let question = match suggestion {
        Some(suggestion) => format!("{question} [{suggestion}]: "),
        None => format!("{question}: "),
    };

    loop {
        let answer = read_answer(&question)?;

        if !answer.is_empty() {
            return Ok(answer);
        }

        if let Some(suggestion) = suggestion {
            return Ok(suggestion.to_owned());
        }
    }
}

/// Continues only if the caller gave `--yes`, or if a person agrees. Show the
/// person first what the command does.
pub(crate) fn confirm(question: &str, yes: bool) -> Result<(), ClientError> {
    if yes {
        return Ok(());
    }

    if !has_terminal() {
        return Err(ClientError::ConfirmationRequired("--yes"));
    }

    let answer = read_answer(&format!("{question} [y/N] "))?;

    if ["y", "yes"].contains(&answer.to_lowercase().as_str()) {
        Ok(())
    } else {
        Err(ClientError::Declined)
    }
}

fn read_answer(question: &str) -> Result<String, ClientError> {
    let mut answer = String::new();

    print_question(question)?;

    let size = io::stdin()
        .read_line(&mut answer)
        .map_err(ClientError::Input)?;

    if size == 0 {
        return Err(ClientError::Declined);
    }

    Ok(answer.trim().to_owned())
}
