use std::{fmt, io, path::PathBuf, process::ExitCode};

use serde_json::{Value, json};
use thiserror::Error;
use trasker_protocol::{ErrorBody, ErrorClass, ExpectedHolder, QuestionRow};
use uuid::Uuid;

use crate::configuration::ConfigurationError;

/// The values that the client read itself for a command. A repeat must send the
/// same ones, but a caller knows only the values that it gave.
#[derive(Debug, Default)]
pub(crate) struct ReadValues {
    pub(crate) version: Option<i64>,
    pub(crate) holder: Option<ExpectedHolder>,
}

impl ReadValues {
    fn add_to(&self, mut body: ErrorBody) -> ErrorBody {
        if let Some(version) = self.version {
            body = body.with("version", version);
        }

        if let Some(holder) = &self.holder {
            body = body
                .with("expected_assignee", holder.expected_assignee.clone())
                .with(
                    "expected_assignee_session",
                    holder.expected_assignee_session.clone(),
                )
                .with("expected_taken_at", holder.expected_taken_at.clone());
        }

        body
    }
}

/// Writes the flags that send the same values again.
impl fmt::Display for ReadValues {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(version) = self.version {
            write!(formatter, " --version {version}")?;
        }

        let Some(ExpectedHolder {
            expected_assignee,
            expected_assignee_session,
            expected_taken_at,
        }) = &self.holder
        else {
            return Ok(());
        };

        if expected_assignee.is_none() {
            return formatter.write_str(" --expected-unassigned");
        }

        for (flag, value) in [
            ("--expected-assignee", expected_assignee),
            ("--expected-session", expected_assignee_session),
            ("--expected-taken-at", expected_taken_at),
        ] {
            if let Some(value) = value {
                write!(formatter, " {flag}={}", shell_word(value))?;
            }
        }

        Ok(())
    }
}

/// A session name can contain any letter, and a caller copies it into a shell.
fn shell_word(text: &str) -> String {
    let is_plain = |character: char| {
        character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.' | ':' | '/')
    };

    if text.chars().all(is_plain) {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

/// The reason that a command did not succeed. The command line finds each one
/// itself, except `Server`.
#[derive(Debug, Error)]
pub(crate) enum ClientError {
    #[error("{0}")]
    Argument(String),
    #[error("The variable {variable} {problem}. Correct it, or remove it.")]
    Variable {
        variable: &'static str,
        problem: &'static str,
    },
    #[error("The connection {address} is wrong: {problem}.")]
    Connection {
        address: String,
        problem: &'static str,
    },
    #[error(
        "TRASKER_AS and TRASKER_TOKEN are both set. Remove one of them, or select a saved token \
         with --as."
    )]
    TwoIdentities,
    #[error(transparent)]
    Configuration(#[from] ConfigurationError),
    #[error(
        "Nothing selects a workspace. Give --workspace or TRASKER_WORKSPACE. {}",
        list("The client configuration has these workspaces", .known)
    )]
    WorkspaceNotSelected { known: Vec<String> },
    #[error(
        "Nothing selects a lane. Give --lane or TRASKER_LANE, or connect this directory with \
         trasker init."
    )]
    LaneNotSelected,
    #[error(
        "{} has the name {name}, or you cannot read it. For a label of a lane, give --lane with \
         its key.",
        .lane.as_ref().map_or_else(
            || "No label of the workspace".to_owned(),
            |lane| format!("No label of the lane {lane}"),
        )
    )]
    LabelNotFound { name: String, lane: Option<String> },
    #[error(
        "No project has the name {name}, or you cannot read it. To see the projects, use: trasker \
         project list --archived"
    )]
    ProjectNotFound { name: String },
    #[error(
        "No status of the lane {lane} has the name {name}. To see its statuses, use: trasker lane \
         show {lane}"
    )]
    StatusNotFound { name: String, lane: String },
    #[error(
        "The lane {key} is archived, so it cannot get new tasks, and nothing changed. An admin of \
         the lane can restore it with trasker lane restore {key}. You can also select a different \
         lane."
    )]
    LaneArchived { key: String },
    #[error(
        "A change to a title or a description needs --version, because it replaces the text that \
         you read. Read the task first: trasker task show {task}"
    )]
    VersionRequired { task: String },
    #[error(
        "With --request-id, a change to a task needs --version too, because a repeat must send the \
         same version. Read the task first: trasker task show {task}"
    )]
    RepeatNeedsVersion { task: String },
    #[error(
        "With --request-id, this command also needs the holder that you read, because a repeat \
         must send the same one. Give --expected-assignee, --expected-session and \
         --expected-taken-at, or --expected-unassigned. Read the task first: trasker task show \
         {task} --json"
    )]
    RepeatNeedsHolder { task: String },
    #[error(
        "A different session holds {task}, so nothing changed. That hold can be newer than the one \
         that you know. Read the holder: trasker task show {task} --json. Only if its work \
         stopped, release the task with --expected-assignee, --expected-session and \
         --expected-taken-at."
    )]
    OtherSessionHolds { task: String },
    #[error(
        "--mine selects the questions of your session, and nothing gives its name. Give --session \
         or TRASKER_SESSION."
    )]
    SessionRequired,
    #[error("{}", ambiguous_question(.task, .questions))]
    QuestionAmbiguous {
        task: String,
        questions: Vec<QuestionRow>,
    },
    #[error(
        "No saved token of the workspace {workspace} has the name {name}. {}",
        list("The saved names are", .saved)
    )]
    SavedTokenUnknown {
        workspace: String,
        name: String,
        saved: Vec<String>,
    },
    #[error(
        "The workspace {workspace} has a saved token with the name {name} already, so nothing \
         changed. Select a different name, or replace that secret with --replace."
    )]
    SavedTokenExists { workspace: String, name: String },
    #[error(
        "The server made the token {token}, but its secret is not saved, so no one can use it. \
         First revoke this token: trasker token revoke {token}. The cause: {cause}"
    )]
    SecretNotSaved { token: Uuid, cause: Box<Self> },
    #[error(
        "The connection is replaced, so the client does not send a saved token to it. Give the \
         secret for this server in TRASKER_TOKEN."
    )]
    TokenRequired,
    #[error(
        "No server answers on {}. If it is on this computer, start it with \
         trasker-server start <workspace>, outside any sandbox. trasker-server list shows the \
         names.",
        .0.display()
    )]
    ServerUnreachable(PathBuf),
    #[error("The server on {} did not complete its reply. Repeat the command later.", .0.display())]
    NoReply(PathBuf),
    #[error(
        "A sandbox or a file permission blocks the socket {}. A server can still be running. \
         Ask a human to permit this socket.",
        .0.display()
    )]
    ConnectionBlocked(PathBuf),
    #[error("Cannot use the socket {}: {source}.", socket.display())]
    Socket { socket: PathBuf, source: io::Error },
    #[error(
        "The reply to the command was lost, and {}, so the command could have succeeded. To learn \
         the result, run the same command again with --request-id {request_id}{}. The server \
         never does it two times. It remembers this request_id for 7 days.",
        .repeat_error.as_ref().map_or_else(
            || "its repeat got no reply".to_owned(),
            |code| format!("its repeat got the error {code}"),
        ),
        .read
    )]
    OutcomeUnknown {
        request_id: String,
        /// The code of the error that the repeat got.
        repeat_error: Option<String>,
        read: Box<ReadValues>,
    },
    #[error(
        "The reply to the command was lost or is not readable, so the server could have made a token. No one can read \
         its secret again, and trasker never repeats this command. List the tokens: trasker token \
         list. Then revoke one that is not wanted: trasker token revoke <id>"
    )]
    TokenOutcomeUnknown,
    #[error(
        "This command does not accept --request-id, because the server does not keep the secret of \
         a token for a repeat. Send the command without it."
    )]
    NotRepeatable,
    #[error(
        "The reply of the server is not known. Use trasker and trasker-server of the same \
         version, then restart the server."
    )]
    ReplyNotKnown,
    #[error(
        "Without a terminal, this command needs {0}. The caller must agree with the values first."
    )]
    ConfirmationRequired(&'static str),
    #[error("Stopped, and changed nothing.")]
    Declined,
    #[error(
        "This command needs a workspace of the client configuration, so it does not operate with \
         a replaced connection. Remove --connection or TRASKER_CONNECTION."
    )]
    ConnectionReplaced,
    #[error("Cannot find the current directory: {0}.")]
    CurrentDirectory(#[source] io::Error),
    #[error("Cannot use the file {}: {source}.", path.display())]
    File { path: PathBuf, source: io::Error },
    #[error("{} is not a file. Give the path of a file on the disk.", .0.display())]
    NotAFile(PathBuf),
    #[error(
        "The file has {actual} bytes, and the maximum is {limit}. Send a smaller file, or add a \
         link with --uri."
    )]
    FileTooLarge { limit: u64, actual: u64 },
    #[error(
        "{} exists already, and trasker never replaces a file. Give a different path with \
         --output.",
        .0.display()
    )]
    OutputExists(PathBuf),
    #[error("Cannot read standard input: {0}.")]
    Input(#[source] io::Error),
    #[error("Cannot start the network code: {0}.")]
    Runtime(#[source] io::Error),
    #[error("Cannot write the output: {0}.")]
    Output(#[source] io::Error),
    #[error("{}", .0.message)]
    Server(ErrorBody),
}

impl ClientError {
    /// The error in the form that the server also uses.
    pub(crate) fn body(&self) -> ErrorBody {
        use ErrorClass::{Internal, Invalid, NotFound, Refused, Unavailable};

        let new = |class, code| ErrorBody::new(class, code, self.to_string());

        match self {
            Self::Argument(_)
            | Self::Variable { .. }
            | Self::Connection { .. }
            | Self::TwoIdentities
            | Self::LaneNotSelected
            | Self::ConnectionReplaced
            | Self::NotRepeatable
            | Self::File { .. }
            | Self::NotAFile(_)
            | Self::CurrentDirectory(_) => new(Invalid, "invalid_value"),
            Self::Configuration(_) => new(Invalid, "config_invalid"),
            Self::WorkspaceNotSelected { known } => {
                new(Invalid, "workspace_not_selected").with("workspaces", known.clone())
            }
            Self::SavedTokenUnknown { saved, .. } => {
                new(Invalid, "saved_token_unknown").with("saved", saved.clone())
            }
            Self::SavedTokenExists { name, .. } => {
                new(Invalid, "saved_token_exists").with("name", name.as_str())
            }
            Self::SecretNotSaved { token, .. } => {
                new(Refused, "secret_not_saved").with("token", token.to_string())
            }
            Self::LabelNotFound { name, .. } => new(NotFound, "not_found")
                .with("object", "label")
                .with("name", name.as_str()),
            Self::ProjectNotFound { name } => new(NotFound, "not_found")
                .with("object", "project")
                .with("name", name.as_str()),
            Self::StatusNotFound { name, .. } => new(NotFound, "not_found")
                .with("object", "status")
                .with("name", name.as_str()),
            Self::LaneArchived { key } => new(Refused, "archived")
                .with("object", "lane")
                .with("name", key.as_str()),
            Self::VersionRequired { .. } | Self::RepeatNeedsVersion { .. } => {
                new(Invalid, "version_required")
            }
            Self::RepeatNeedsHolder { .. } | Self::OtherSessionHolds { .. } => {
                new(Invalid, "holder_required")
            }
            Self::SessionRequired => new(Invalid, "session_required"),
            Self::QuestionAmbiguous { task, questions } => {
                let questions: Vec<_> = questions.iter().map(question_facts).collect();

                new(Invalid, "question_ambiguous")
                    .with("task", task.as_str())
                    .with("questions", questions)
            }
            Self::FileTooLarge { limit, actual } => new(Invalid, "too_large")
                .with("limit", *limit)
                .with("actual", *actual),
            Self::OutputExists(path) => {
                new(Invalid, "output_exists").with("output", path.to_string_lossy())
            }
            Self::TokenRequired => new(Invalid, "token_required"),
            Self::ServerUnreachable(_) | Self::NoReply(_) | Self::Socket { .. } => {
                new(Unavailable, "server_unreachable")
            }
            Self::ConnectionBlocked(_) => new(Unavailable, "connection_blocked"),
            Self::TokenOutcomeUnknown => new(Unavailable, "outcome_unknown"),
            Self::OutcomeUnknown {
                request_id,
                repeat_error,
                read,
            } => {
                let body = new(Unavailable, "outcome_unknown")
                    .with("request_id", request_id.as_str())
                    .with("repeat_error", repeat_error.clone());

                read.add_to(body)
            }
            Self::ConfirmationRequired(_) | Self::Declined => new(Refused, "confirmation_required"),
            Self::ReplyNotKnown | Self::Runtime(_) | Self::Input(_) | Self::Output(_) => {
                new(Internal, "internal_error")
            }
            Self::Server(body) => body.clone(),
        }
    }

    /// The table is in `docs/design/errors.md`.
    pub(crate) fn exit_code(&self) -> ExitCode {
        match self.body().class {
            ErrorClass::Invalid => 2,
            ErrorClass::Unavailable => 4,
            ErrorClass::Unauthenticated
            | ErrorClass::Denied
            | ErrorClass::NotFound
            | ErrorClass::Conflict
            | ErrorClass::Refused
            | ErrorClass::Internal => 1,
        }
        .into()
    }
}

/// Lists the questions, because the caller must select one of them.
fn ambiguous_question(task: &str, questions: &[QuestionRow]) -> String {
    if questions.is_empty() {
        return format!(
            "{task} has no open question to you or from you, or it is closed, so nothing changed. \
             To reply to a question of others or on a closed task, give the identifier of the \
             question: trasker comment list {task}"
        );
    }

    let mut lines = vec![format!(
        "{task} has {} open questions to you or from you, so nothing changed. Give the \
         identifier of one of them:",
        questions.len()
    )];

    lines.extend(questions.iter().map(|question| {
        format!(
            "  {}  {} asks {}: {}",
            question.id,
            question.author.handle,
            question.asked_actor.handle,
            start_of(&question.body)
        )
    }));

    lines.join("\n")
}

fn question_facts(question: &QuestionRow) -> Value {
    json!({
        "id": question.id,
        "author": question.author,
        "asked_actor": question.asked_actor,
        "body": start_of(&question.body),
    })
}

/// The start of a long text on one line, which is sufficient to know it again.
fn start_of(text: &str) -> String {
    const MAX_CHARACTERS: usize = 80;

    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");

    match line.char_indices().nth(MAX_CHARACTERS) {
        Some((end, _)) => format!("{}...", &line[..end]),
        None => line,
    }
}

pub(crate) fn list(title: &str, names: &[String]) -> String {
    let names = if names.is_empty() {
        "none".to_owned()
    } else {
        names.join(", ")
    };

    format!("{title}: {names}.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flags_of_the_read_values_are_safe_in_a_shell() {
        let read = |session: Option<&str>| ReadValues {
            version: Some(41),
            holder: Some(ExpectedHolder {
                expected_assignee: Some("greg".to_owned()),
                expected_assignee_session: session.map(ToOwned::to_owned),
                expected_taken_at: Some("2026-12-31T16:00:00.000Z".to_owned()),
            }),
        };

        assert_eq!(
            read(Some("-it's; $HOME")).to_string(),
            " --version 41 --expected-assignee=greg --expected-session='-it'\\''s; $HOME' \
             --expected-taken-at=2026-12-31T16:00:00.000Z"
        );
        assert_eq!(
            read(None).to_string(),
            " --version 41 --expected-assignee=greg --expected-taken-at=2026-12-31T16:00:00.000Z"
        );
    }
}
