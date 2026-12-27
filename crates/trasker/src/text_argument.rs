use std::io::{self, Read};

use crate::error::ClientError;

/// Reads the text arguments of one command. The value `-` stands for standard
/// input.
#[derive(Debug, Default)]
pub(crate) struct TextArguments {
    is_input_read: bool,
}

impl TextArguments {
    /// Gives a text of one line. Programs such as `echo` add a line end, so
    /// standard input loses one.
    pub(crate) fn one_line(&mut self, argument: String) -> Result<String, ClientError> {
        let is_input = argument == "-";
        let mut text = self.exact(argument)?;

        if is_input && text.ends_with('\n') {
            text.pop();

            if text.ends_with('\r') {
                text.pop();
            }
        }

        Ok(text)
    }

    /// Gives the text of an argument, exactly as the caller wrote it.
    pub(crate) fn exact(&mut self, argument: String) -> Result<String, ClientError> {
        if argument != "-" {
            return Ok(argument);
        }

        if self.is_input_read {
            return Err(ClientError::Argument(
                "Only one argument of a command can be -, which reads standard input.".to_owned(),
            ));
        }

        self.is_input_read = true;

        let mut bytes = Vec::new();

        io::stdin()
            .read_to_end(&mut bytes)
            .map_err(ClientError::Input)?;

        String::from_utf8(bytes).map_err(|_| {
            ClientError::Argument("The text in standard input is not UTF-8.".to_owned())
        })
    }
}
