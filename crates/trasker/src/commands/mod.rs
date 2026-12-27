//! The commands. Each one has a struct for its arguments, one function that
//! makes the request, and one that writes the reply as text.

pub(crate) mod actor;
pub(crate) mod artifact;
pub(crate) mod comment;
pub(crate) mod event;
pub(crate) mod grant;
pub(crate) mod guide;
pub(crate) mod init;
pub(crate) mod label;
pub(crate) mod lane;
pub(crate) mod project;
pub(crate) mod question;
pub(crate) mod relation;
pub(crate) mod search;
pub(crate) mod status;
pub(crate) mod summary;
pub(crate) mod task;
pub(crate) mod token;
pub(crate) mod workspace;

use std::process::ExitCode;

use clap::{
    Args,
    builder::{PossibleValuesParser, TypedValueParser},
};
use serde::de::DeserializeOwned;
use serde_json::Value;
use trasker_protocol::{Call, Choice, Edit, ExternalOrigin, MAX_PAGE_ROWS, Page, PageRequest};

use crate::{
    arguments::{Arguments, Command, CommonArguments},
    connection::{self, Reply},
    error::ClientError,
    output::Output,
    selection::Selection,
};

/// How a command that no one refused ends.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Completion {
    Done,
    /// The caller asked for something that does not exist yet, such as work.
    NothingYet,
}

impl From<Completion> for ExitCode {
    fn from(completion: Completion) -> Self {
        match completion {
            Completion::Done => Self::SUCCESS,
            Completion::NothingYet => Self::from(3),
        }
    }
}

pub(crate) fn run(arguments: Arguments, output: Output) -> Result<Completion, ClientError> {
    let Arguments { common, command } = arguments;

    match command {
        Command::Init(arguments) => init::run(&arguments, &common, output),
        Command::Actor(command) => actor::run(command, &common, output),
        Command::Artifact(command) => artifact::run(command, &common, output),
        Command::Comment(command) => comment::run(command, &common, output),
        Command::Event(command) => event::run(command, &common, output),
        Command::Grant(command) => grant::run(command, &common, output),
        Command::Guide => guide::run(),
        Command::Label(command) => label::run(command, &common, output),
        Command::Lane(command) => lane::run(command, &common, output),
        Command::Project(command) => project::run(command, &common, output),
        Command::Question(command) => question::run(command, &common, output),
        Command::Relation(command) => relation::run(command, &common, output),
        Command::Search(arguments) => search::run(arguments, &common, output),
        Command::Status(command) => status::run(command, &common, output),
        Command::Summary(arguments) => summary::run(&arguments, &common, output),
        Command::Task(command) => return task::run(*command, &common, output),
        Command::Token(command) => token::run(command, &common, output),
        Command::Workspace(command) => workspace::run(command, &common, output),
    }
    .map(|()| Completion::Done)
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
    accept(output, connection::send(selection, request)?)
}

/// Gives the body of a reply that is not an error, and prints the notices.
fn accept(output: Output, reply: Reply) -> Result<Value, ClientError> {
    if reply.has_no_grants {
        output.notice(
            "no_grants",
            "This actor has no grants, so it cannot read or change anything. Ask an admin.",
        );
    }

    let body = reply.result.map_err(ClientError::Server)?;

    if body["repeated"] == true {
        output.notice(
            "repeated",
            "The server did this command before, so it changed nothing now. The result shows the \
             current state.",
        );
    }

    Ok(body)
}

/// The flag of each command that writes a text.
#[derive(Debug, Args)]
pub(crate) struct OriginArguments {
    /// Mark the text as external, because it came from outside, such as an email
    #[arg(long, value_name = "ORIGIN", value_parser = choices::<ExternalOrigin>())]
    origin: Option<ExternalOrigin>,
}

/// The flags of each list.
#[derive(Debug, Default, Args)]
pub(crate) struct PageArguments {
    /// The number of rows in a page, from 1 to 200. Without it, 50
    #[arg(long, value_name = "ROWS")]
    limit: Option<u32>,

    /// Continue after this cursor
    #[arg(long, value_name = "CURSOR")]
    after: Option<String>,

    /// Get all pages
    #[arg(long)]
    all: bool,
}

/// Prints one page of a list, or all pages. `request` asks for one page.
fn list<C: Call<Response = Page<T>>, T: DeserializeOwned>(
    selection: &Selection,
    output: Output,
    arguments: PageArguments,
    request: impl Fn(PageRequest) -> C,
    text: impl FnOnce(&Page<T>) -> String,
) -> Result<(), ClientError> {
    let reply = pages(selection, output, arguments, request)?;
    let cursor = reply["next_cursor"].as_str().map(ToOwned::to_owned);

    output.reply(reply, text)?;

    if let Some(cursor) = cursor {
        output.notice(
            "more_rows",
            &format!("There are more rows. To continue, repeat the command with --after {cursor}"),
        );
    }

    Ok(())
}

/// Gives the reply for one page. With `all`, its rows are the rows of all pages.
fn pages<C: Call>(
    selection: &Selection,
    output: Output,
    arguments: PageArguments,
    request: impl Fn(PageRequest) -> C,
) -> Result<Value, ClientError> {
    let PageArguments { limit, after, all } = arguments;
    let limit = limit.or(all.then_some(MAX_PAGE_ROWS));
    let next = |after| exchange(selection, output, &request(PageRequest { limit, after }));
    let mut reply = next(after)?;

    while let Some(cursor) = reply["next_cursor"].as_str().filter(|_| all) {
        let mut page = next(Some(cursor.to_owned()))?;
        let (Some(rows), Some(more)) =
            (reply["items"].as_array_mut(), page["items"].as_array_mut())
        else {
            return Err(ClientError::ReplyNotKnown);
        };

        rows.append(more);
        reply["next_cursor"] = page["next_cursor"].take();
    }

    Ok(reply)
}

/// Gives the rows of all pages of a list, for a command that needs them itself.
fn all_rows<C, Row>(
    selection: &Selection,
    output: Output,
    request: impl Fn(PageRequest) -> C,
) -> Result<Vec<Row>, ClientError>
where
    C: Call<Response = Page<Row>>,
    Row: DeserializeOwned,
{
    let all = PageArguments {
        all: true,
        ..PageArguments::default()
    };
    let reply = pages(selection, output, all, request)?;
    let page: Page<Row> = serde_json::from_value(reply).map_err(|_| ClientError::ReplyNotKnown)?;

    Ok(page.items)
}

/// The end of the row of an object that can be archived.
fn archived_mark(is_archived: bool) -> &'static str {
    if is_archived { "  (archived)" } else { "" }
}

/// Adds the lines for the values that a label and a status can have.
fn with_details(row: String, description: Option<&str>, color: Option<&str>) -> String {
    let mut lines = vec![row];

    lines.extend(description.map(|text| format!("  {text}")));
    lines.extend(color.map(|color| format!("  Color: {color}")));

    lines.join("\n")
}

/// Gives each line of a long text an indent, so that the text cannot look like
/// a different part of the output.
fn indented(text: &str) -> String {
    let lines: Vec<_> = text
        .lines()
        .map(|line| format!("  {line}").trim_end().to_owned())
        .collect();

    lines.join("\n")
}

/// The command line accepts a key in each case, and the API only one.
fn key(text: &str) -> String {
    text.to_ascii_uppercase()
}

fn keys(texts: &[String]) -> Vec<String> {
    texts.iter().map(|text| key(text)).collect()
}

/// Permits the names of a fixed list, and shows them in the help.
fn choices<T: Choice + Send + Sync>() -> impl TypedValueParser<Value = T> {
    PossibleValuesParser::new(T::ALL.iter().map(|choice| choice.name()))
        .try_map(|name| T::from_name(&name).ok_or("it is not in the list"))
}

/// Joins a flag that gives a value with `--clear`, which removes it.
fn edit(flag: &str, value: Option<String>, clear: bool) -> Result<Edit<String>, ClientError> {
    match (value, clear) {
        (Some(_), true) => Err(ClientError::Argument(format!(
            "{flag} gives a value, and --clear removes it. Use only one of them."
        ))),
        (Some(value), false) => Ok(Edit::Set(value)),
        (None, true) => Ok(Edit::Clear),
        (None, false) => Ok(Edit::Keep),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use clap::CommandFactory;
    use trasker_protocol::Operation;

    use super::*;

    /// The commands that send no single operation, each with its reason.
    const WITHOUT_OPERATION: [(&str, &str, &str); 3] = [
        ("artifact", "download", "its reply is a file and not JSON"),
        ("guide", "", "it prints a fixed text"),
        ("init", "", "it changes the client configuration"),
    ];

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
