//! The commands. Each one has a struct for its arguments, one function that
//! makes the request, and one that writes the reply as text.

pub(crate) mod init;
pub(crate) mod lane;
pub(crate) mod task;

use serde_json::Value;
use trasker_protocol::Call;

use crate::{
    arguments::{Arguments, Command, CommonArguments},
    connection,
    error::ClientError,
    output::Output,
    selection::Selection,
};

pub(crate) fn run(arguments: Arguments, output: Output) -> Result<(), ClientError> {
    let Arguments { common, command } = arguments;

    match command {
        Command::Init(arguments) => init::run(&arguments, &common, output),
        Command::Lane(command) => lane::run(command, &common, output),
        Command::Task(command) => task::run(command, &common, output),
    }
}

/// Sends one request, and prints the reply. `text` writes it for a person or an
/// agent.
fn call<C: Call>(
    common: &CommonArguments,
    output: Output,
    request: &C,
    text: impl FnOnce(&C::Response) -> String,
) -> Result<(), ClientError> {
    call_with(&Selection::find(common)?, output, request, text)
}

/// The same for a command that needs the selection to make its request.
fn call_with<C: Call>(
    selection: &Selection,
    output: Output,
    request: &C,
    text: impl FnOnce(&C::Response) -> String,
) -> Result<(), ClientError> {
    output.reply(exchange(selection, output, request)?, text)
}

/// Sends one request, and gives the body of the reply.
fn exchange<C: Call>(
    selection: &Selection,
    output: Output,
    request: &C,
) -> Result<Value, ClientError> {
    let reply = connection::send(selection, request)?;

    if reply.has_no_grants {
        output.notice(
            "no_grants",
            "This actor has no grants, so it cannot read or change anything. Ask an admin.",
        );
    }

    reply.result.map_err(ClientError::Server)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use clap::CommandFactory;
    use trasker_protocol::Operation;

    use super::*;

    /// The commands that send no single operation, each with its reason.
    const WITHOUT_OPERATION: [(&str, &str, &str); 1] =
        [("init", "", "it changes the client configuration")];

    /// The operations that no command sends, each with its reason.
    const WITHOUT_COMMAND: [(&str, &str, &str); 0] = [];

    fn names(list: &[(&str, &str, &str)]) -> BTreeSet<(String, String)> {
        list.iter()
            .map(|(object, name, _)| ((*object).to_owned(), (*name).to_owned()))
            .collect()
    }

    #[test]
    fn each_operation_has_a_command_and_each_command_an_operation() {
        let parser = Arguments::command();
        let commands: BTreeSet<_> = parser
            .get_subcommands()
            .flat_map(|object| {
                let operations: Vec<_> = object.get_subcommands().collect();
                let object = object.get_name().to_owned();

                // A command such as `trasker summary` stands alone.
                if operations.is_empty() {
                    return vec![(object, String::new())];
                }

                operations
                    .into_iter()
                    .map(|operation| (object.clone(), operation.get_name().to_owned()))
                    .collect()
            })
            .collect();
        let operations: BTreeSet<_> = Operation::ALL
            .into_iter()
            .map(|operation| {
                let entry = operation.entry();

                (entry.object.to_owned(), entry.name.to_owned())
            })
            .collect();

        assert_eq!(
            commands
                .difference(&names(&WITHOUT_OPERATION))
                .collect::<Vec<_>>(),
            operations
                .difference(&names(&WITHOUT_COMMAND))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn the_parser_has_no_mistakes() {
        Arguments::command().debug_assert();
    }
}
