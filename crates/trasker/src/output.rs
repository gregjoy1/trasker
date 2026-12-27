use std::{
    fmt::Write as _,
    io::{self, Write},
    process::ExitCode,
};

use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use trasker_protocol::ErrorReply;

use crate::error::ClientError;

/// Writes everything that the program prints, as text or as JSON.
///
/// Text can come from outside, so nothing else prints. A control character
/// could change what a person sees in the terminal.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Output {
    json: bool,
}

impl Output {
    pub(crate) fn new(json: bool) -> Self {
        Self { json }
    }

    /// Prints the reply of a server. `text` writes it for a person or an agent.
    pub(crate) fn reply<T: DeserializeOwned>(
        self,
        reply: Value,
        text: impl FnOnce(&T) -> String,
    ) -> Result<(), ClientError> {
        if self.json {
            // The reply as it came, because a newer server can send more fields.
            return print(&with_escaped_control_characters(&reply.to_string()));
        }

        let reply = serde_json::from_value(reply).map_err(|_| ClientError::ReplyNotKnown)?;

        print_text(&text(&reply))
    }

    /// Prints a fact beside the result to standard error.
    pub(crate) fn notice(self, code: &str, message: &str) {
        self.beside(
            &json!({"notice": {"code": code, "message": message}}),
            &format!("Notice: {message}"),
        );
    }

    /// Prints what a command will do to standard error, before it asks.
    pub(crate) fn preview(self, code: &str, text: &str) {
        self.beside(&json!({"notice": {"code": code, "message": text}}), text);
    }

    /// Prints an error to standard error, and gives the exit code of its class.
    pub(crate) fn error(self, error: &ClientError) -> ExitCode {
        let body = error.body();
        let text = format!("{}: {}", body.code, body.message);

        self.beside(&ErrorReply { error: body }, &text);

        error.exit_code()
    }

    fn beside(self, json: &impl Serialize, text: &str) {
        let line = if self.json {
            serde_json::to_string(json).map(|json| with_escaped_control_characters(&json))
        } else {
            Ok(without_control_characters(text))
        };

        // Nothing more is possible if standard error is closed.
        if let Ok(line) = line {
            writeln!(io::stderr(), "{line}").ok();
        }
    }
}

/// Writes the bytes of a file to standard output, exactly as they are. The caller
/// asked for them, so this is the only output that can have control characters.
pub(crate) fn write_file(part: &[u8]) -> Result<(), ClientError> {
    let mut stdout = io::stdout();

    done_if_closed(stdout.write_all(part).and_then(|()| stdout.flush()))
}

/// Prints a text to standard output.
pub(crate) fn print_text(text: &str) -> Result<(), ClientError> {
    print(&without_control_characters(text.trim_end()))
}

/// Asks a person at the terminal. The answer comes on the same line.
pub(crate) fn print_question(text: &str) -> Result<(), ClientError> {
    let mut terminal = io::stderr();

    write!(terminal, "{}", without_control_characters(text))
        .and_then(|()| terminal.flush())
        .map_err(ClientError::Output)
}

fn print(line: &str) -> Result<(), ClientError> {
    done_if_closed(writeln!(io::stdout(), "{line}"))
}

fn done_if_closed(result: io::Result<()>) -> Result<(), ClientError> {
    match result {
        // The reader has all that it wants, as in `trasker lane list | head -1`.
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        result => result.map_err(ClientError::Output),
    }
}

fn without_control_characters(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_control() || matches!(character, '\n' | '\t'))
        .collect()
}

/// JSON permits U+007F to U+009F as they are, and a terminal can obey them. In
/// JSON on one line, a control character is always inside a string.
fn with_escaped_control_characters(json: &str) -> String {
    let mut escaped = String::with_capacity(json.len());

    for character in json.chars() {
        if character.is_control() {
            // A write to a `String` cannot fail.
            write!(escaped, "\\u{:04x}", u32::from(character)).ok();
        } else {
            escaped.push(character);
        }
    }

    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOSTILE: &str = "a\u{1b}[31mb\u{9b}2Jc\u{7f}d\re\u{7}";

    #[test]
    fn text_has_no_terminal_control_characters() {
        assert_eq!(without_control_characters(HOSTILE), "a[31mb2Jcde");
        assert_eq!(without_control_characters("one\n\ttwo"), "one\n\ttwo");
    }

    #[test]
    fn json_keeps_the_value_without_a_control_character() {
        let value = json!({"name": HOSTILE});
        let printed = with_escaped_control_characters(&value.to_string());

        assert!(!printed.chars().any(char::is_control));
        assert_eq!(serde_json::from_str::<Value>(&printed).unwrap(), value);
    }
}
