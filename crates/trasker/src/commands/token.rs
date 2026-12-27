use std::{fs, io, path::Path};

use clap::{Args, Subcommand};
use serde::Deserialize;
use serde_json::{Value, json};
use trasker_protocol::{
    Choice, CreateToken, CreatedToken, ListTokens, Page, RevokeToken, Token, TokenKind,
};

use super::{PageArguments, call, choices, exchange, list, pages};
use crate::{
    arguments::CommonArguments,
    configuration::{ConfigurationError, usual_token_file},
    configuration_file::{ConfigurationFile, SavedToken},
    error::ClientError,
    output::Output,
    secret_file::SecretFile,
    selection::{Selection, configuration_path, refuse_replaced_connection},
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

    /// Save the secret under this name for `--as`, and do not print it. It is also
    /// the name of the token, unless `--name` gives a different one
    #[arg(long, value_name = "NAME")]
    save: Option<String>,

    /// Permit a saved name that exists. It gets the new secret, and its old token
    /// still operates until you revoke it
    #[arg(long, requires = "save")]
    replace: bool,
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
            if let Some(save) = arguments.save.clone() {
                return create_and_save(&save, arguments, common, output);
            }

            let request = create(arguments)?;
            let (reply, _) = make(&Selection::find(common)?, output, &request)?;

            output.reply(reply, with_secret)?;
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
        save,
        replace: _,
    } = arguments;
    let mut texts = TextArguments::default();

    Ok(CreateToken {
        actor,
        name: name.map(|text| texts.one_line(text)).transpose()?.or(save),
        kind,
        expires_at,
    })
}

/// Sends the command. The client never repeats it, so a reply that it cannot read
/// is as bad as a lost one.
fn make(
    selection: &Selection,
    output: Output,
    request: &CreateToken,
) -> Result<(Value, CreatedToken), ClientError> {
    let reply = exchange(selection, output, request).map_err(|error| match error {
        ClientError::ReplyNotKnown => ClientError::TokenOutcomeUnknown,
        error => error,
    })?;
    let created =
        CreatedToken::deserialize(&reply).map_err(|_| ClientError::TokenOutcomeUnknown)?;

    Ok((reply, created))
}

/// `docs/design/running.md`, "Identity", gives the rules. Everything that can
/// fail before the command does so, because each later failure leaves a token
/// that no one can use.
fn create_and_save(
    save: &str,
    arguments: CreateArguments,
    common: &CommonArguments,
    output: Output,
) -> Result<(), ClientError> {
    check_saved_name(save)?;
    refuse_replaced_connection(common)?;

    let selection = Selection::find(common)?;
    let workspace = selection
        .workspace
        .as_deref()
        .ok_or(ClientError::ConnectionReplaced)?;
    let configuration = ConfigurationFile::find(
        configuration_path(common)?,
        "run trasker token create again.",
    )?;
    let configured = configuration
        .configuration
        .workspaces
        .get(workspace)
        .and_then(|workspace| workspace.tokens.get(save));
    let replaces = configured.is_some();
    let permits_replace = arguments.replace;

    if replaces && !permits_replace {
        return Err(ClientError::SavedTokenExists {
            workspace: workspace.to_owned(),
            name: save.to_owned(),
        });
    }

    let path = match configured {
        Some(path) => path.clone(),
        None => usual_token_file(workspace, save)?,
    };
    let saved = SavedToken {
        workspace,
        name: save,
        file: &path,
    };
    let request = create(arguments)?;
    let mut made = None;
    let mut wrote_file = false;

    let result = configuration.add_token(&saved, replaces, || {
        let file = SecretFile::prepare(&path, replaces)
            .map_err(|source| file_error(save, &path, source))?;
        let (_, created) = make(&selection, output, &request)?;
        let created = made.insert(created);

        file.save(created.secret.expose())
            .map_err(|source| file_error(save, &path, source))?;
        wrote_file = true;

        Ok(())
    });
    let CreatedToken { token, .. } = match (result, made) {
        (Ok(()), Some(created)) => created,
        // `add_token` always calls the function before it succeeds.
        (Ok(()), None) => return Err(ClientError::TokenOutcomeUnknown),
        (Err(error), None) => return Err(error),
        (Err(error), Some(created)) => {
            // No name leads to a new file, and it would block the next try.
            if wrote_file && !replaces {
                fs::remove_file(&path).ok();
            }

            return Err(ClientError::SecretNotSaved {
                token: created.token.id,
                cause: Box::new(error),
            });
        }
    };

    let others = if permits_replace {
        other_tokens(&selection, output, &token)
    } else {
        None
    };

    print_saved(output, &saved, &token, others)
}

fn print_saved(
    output: Output,
    saved: &SavedToken<'_>,
    token: &Token,
    others: Option<Vec<Token>>,
) -> Result<(), ClientError> {
    let mut reply = json!(token);
    let mut text = format!(
        "{}\n  Saved as {} in {}",
        row(token),
        saved.name,
        saved.file.display()
    );

    reply["saved_as"] = saved.name.into();
    reply["file"] = json!(saved.file);

    if let Some(others) = others {
        reply["other_tokens"] = json!(others);

        if !others.is_empty() {
            let rows: Vec<_> = others.iter().map(row).collect();

            text = format!(
                "{text}\nThese other tokens of {} still operate. To stop one, use trasker token \
                 revoke <id>:\n{}",
                token.actor.handle,
                rows.join("\n")
            );
        }
    }

    output.reply(reply, |_: &Value| text)
}

/// The other tokens of the same actor that operate. The new token is saved
/// already, so a failure here gives only a notice.
fn other_tokens(selection: &Selection, output: Output, new: &Token) -> Option<Vec<Token>> {
    let all = PageArguments {
        all: true,
        ..PageArguments::default()
    };
    let tokens = pages(selection, output, all, |page| ListTokens { page }).and_then(|reply| {
        Page::<Token>::deserialize(&reply).map_err(|_| ClientError::ReplyNotKnown)
    });

    match tokens {
        Ok(page) => Some(
            page.items
                .into_iter()
                .filter(|token| {
                    token.is_usable && token.actor.id == new.actor.id && token.id != new.id
                })
                .collect(),
        ),
        Err(error) => {
            output.notice(
                "other_tokens_unknown",
                &format!(
                    "The new secret is saved, but the client cannot list the other tokens of {}. \
                     Use trasker token list. The cause: {error}",
                    new.actor.handle
                ),
            );

            None
        }
    }
}

/// The name becomes the name of a file, so it cannot be a path.
fn check_saved_name(name: &str) -> Result<(), ClientError> {
    let is_correct = name.len() <= 100
        && name.starts_with(|first: char| first.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte));

    if is_correct {
        return Ok(());
    }

    Err(ClientError::Argument(
        "--save needs a name of 1 to 100 letters, digits, hyphens, underscores and periods. It \
         starts with a letter or a digit."
            .to_owned(),
    ))
}

fn file_error(name: &str, path: &Path, source: io::Error) -> ClientError {
    let (name, path) = (name.to_owned(), path.to_owned());

    if source.kind() == io::ErrorKind::AlreadyExists {
        ConfigurationError::TokenFileExists { name, path }.into()
    } else {
        ConfigurationError::TokenFileWrite { name, path, source }.into()
    }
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
