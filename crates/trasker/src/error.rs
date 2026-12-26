use std::{io, path::PathBuf, process::ExitCode};

use thiserror::Error;
use trasker_protocol::{ErrorBody, ErrorClass};

use crate::configuration::ConfigurationError;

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
        "No saved token of the workspace {workspace} has the name {name}. {}",
        list("The saved names are", .saved)
    )]
    SavedTokenUnknown {
        workspace: String,
        name: String,
        saved: Vec<String>,
    },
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
        "The server gave no reply to the command and to its repeat, so the command could have \
         succeeded. To learn the result, run the same command again with --request-id \
         {request_id}{}. The server never does it two times. It remembers this request_id for 7 \
         days.",
        .read_version.map_or_default(|version| format!(" --version {version}"))
    )]
    OutcomeUnknown {
        request_id: String,
        /// The version that the client read itself. A repeat must send the same
        /// one, but a caller knows only the version that it gave.
        read_version: Option<i64>,
    },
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
        "trasker init needs a workspace of the client configuration, so it does not operate with \
         a replaced connection. Remove --connection or TRASKER_CONNECTION."
    )]
    ConnectionReplaced,
    #[error("Cannot find the current directory: {0}.")]
    CurrentDirectory(#[source] io::Error),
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
            | Self::CurrentDirectory(_) => new(Invalid, "invalid_value"),
            Self::Configuration(_) => new(Invalid, "config_invalid"),
            Self::WorkspaceNotSelected { known } => {
                new(Invalid, "workspace_not_selected").with("workspaces", known.clone())
            }
            Self::SavedTokenUnknown { saved, .. } => {
                new(Invalid, "saved_token_unknown").with("saved", saved.clone())
            }
            Self::LabelNotFound { name, .. } => new(NotFound, "not_found")
                .with("object", "label")
                .with("name", name.as_str()),
            Self::VersionRequired { .. } | Self::RepeatNeedsVersion { .. } => {
                new(Invalid, "version_required")
            }
            Self::TokenRequired => new(Invalid, "token_required"),
            Self::ServerUnreachable(_) | Self::NoReply(_) | Self::Socket { .. } => {
                new(Unavailable, "server_unreachable")
            }
            Self::ConnectionBlocked(_) => new(Unavailable, "connection_blocked"),
            Self::OutcomeUnknown {
                request_id,
                read_version,
            } => {
                let body =
                    new(Unavailable, "outcome_unknown").with("request_id", request_id.as_str());

                match read_version {
                    Some(version) => body.with("version", *version),
                    None => body,
                }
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

pub(crate) fn list(title: &str, names: &[String]) -> String {
    let names = if names.is_empty() {
        "none".to_owned()
    } else {
        names.join(", ")
    };

    format!("{title}: {names}.")
}
