use clap::{Args, Subcommand};
use trasker_protocol::{
    Choice, CreateToken, CreatedToken, ListTokens, Page, RevokeToken, Token, TokenKind,
};

use super::{PageArguments, call, choices, list};
use crate::{
    arguments::CommonArguments,
    error::ClientError,
    output::Output,
    selection::Selection,
    text_argument::TextArguments,
    time::{local_time, time_argument},
};

#[derive(Debug, Subcommand)]
pub(crate) enum TokenCommand {
    /// Make a token for an actor, and print its secret one time. It needs `admin`
    /// on the workspace
    Create(CreateArguments),
    /// List your own tokens, or all tokens for a workspace admin. The oldest one
    /// is first
    List(PageArguments),
    /// Stop a token. No one can start it again. It needs `admin` on the workspace
    Revoke(RevokeArguments),
}

#[derive(Debug, Args)]
pub(crate) struct CreateArguments {
    /// The handle of the actor that the token proves, or its identifier
    actor: String,

    /// A name that tells the tokens of the actor apart. Without it, the name of
    /// the kind. `-` reads standard input
    #[arg(long)]
    name: Option<String>,

    /// Who uses the token. Without it, the kind of the actor
    #[arg(long, value_parser = choices::<TokenKind>())]
    kind: Option<TokenKind>,

    /// When the token stops: a date, which means the end of that day here, or a
    /// time with an offset. Without it, only `token revoke` stops the token
    #[arg(long, value_name = "TIME", value_parser = time_argument)]
    expires_at: Option<String>,
}

#[derive(Debug, Args)]
pub(crate) struct RevokeArguments {
    /// The identifier of the token, from `token list`. A name is not sufficient,
    /// because many tokens can have the same one
    token: String,
}

pub(super) fn run(
    command: TokenCommand,
    common: &CommonArguments,
    output: Output,
) -> Result<(), ClientError> {
    match command {
        TokenCommand::Create(arguments) => {
            call(common, output, &create(arguments)?, with_secret)?;
            output.notice(
                "secret_shown_once",
                "No one can read this secret again. Save it now, where only its user can read it.",
            );

            Ok(())
        }
        TokenCommand::List(page) => {
            let selection = Selection::find(common)?;

            list(&selection, output, page, |page| ListTokens { page }, rows)
        }
        TokenCommand::Revoke(RevokeArguments { token }) => {
            call(common, output, &RevokeToken { token }, row)
        }
    }
}

fn create(arguments: CreateArguments) -> Result<CreateToken, ClientError> {
    let CreateArguments {
        actor,
        name,
        kind,
        expires_at,
    } = arguments;
    let mut texts = TextArguments::default();

    Ok(CreateToken {
        actor,
        name: name.map(|text| texts.one_line(text)).transpose()?,
        kind,
        expires_at,
    })
}

fn with_secret(created: &CreatedToken) -> String {
    format!(
        "{}\n  Secret: {}",
        row(&created.token),
        created.secret.expose()
    )
}

/// Each caller has a token, but a page after a cursor can be empty.
fn rows(page: &Page<Token>) -> String {
    if page.items.is_empty() {
        return "No tokens.".to_owned();
    }

    page.items.iter().map(row).collect::<Vec<_>>().join("\n")
}

fn row(token: &Token) -> String {
    let Token {
        id,
        name,
        actor,
        kind,
        expires_at,
        revoked_at,
        is_usable,
        ..
    } = token;
    let state = if revoked_at.is_some() {
        Some("revoked".to_owned())
    } else if *is_usable {
        None
    } else {
        Some("does not operate".to_owned())
    };
    let expires = expires_at
        .as_ref()
        .map(|time| format!("expires {}", local_time(time)));
    let notes: Vec<_> = [state, expires].into_iter().flatten().collect();
    let notes = if notes.is_empty() {
        String::new()
    } else {
        format!("  ({})", notes.join(", "))
    };

    format!(
        "{id}  {:<16}  {:<6}  {name}{notes}",
        actor.handle,
        kind.name()
    )
}
