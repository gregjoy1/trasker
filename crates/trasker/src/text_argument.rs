use std::io::{self, Read};

use crate::error::ClientError;

/// Reads the text arguments of one command. The value `-` stands for standard
/// input.
#[derive(Debug, Default)]
pub(crate) struct TextArguments {
    is_input_read: bool,
}

impl TextArguments {
    /// Gives the text of an argument, exactly as the caller wrote it.
    pub(crate) fn read(&mut self, argument: String) -> Result<String, ClientError> {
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
