use std::{
    env, fmt, fs,
    num::NonZeroU32,
    path::{Path, PathBuf},
    time::Duration,
};

use crate::{
    arguments::CommonArguments,
    configuration::{
        Configuration, ConfigurationError, ConfiguredWorkspace, DirectoryEntry, MentionLimit,
        MentionLimitError,
    },
    directory::Location,
    error::ClientError,
};

/// The usual time for a reply, in seconds.
const USUAL_TIME_LIMIT: u32 = 30;

/// The server, the identity and the session of one command.
///
/// `docs/design/running.md`, "Client configuration" and "Identity", gives the
/// rules. The client finds each value separately: the flag, the variable, the
/// configuration.
#[derive(Debug)]
pub(crate) struct Selection {
    /// The local name of the workspace. A replaced connection has none.
    pub(crate) workspace: Option<String>,
    pub(crate) socket: PathBuf,
    pub(crate) secret: Secret,
    pub(crate) session: Option<String>,
    /// The time for each reply.
    pub(crate) time_limit: Duration,
    /// The maximum number of mentions in the client configuration.
    configured_mentions: Option<MentionLimit>,
    /// The time without data during the transfer of a file.
    pub(crate) idle_limit: Duration,
    /// The caller names the command itself, because it can be a repeat.
    pub(crate) request_id: Option<String>,
    /// The key of the lane in `TRASKER_LANE` or of the directory. A flag of the
    /// command replaces it.
    pub(crate) lane: Option<String>,
}

/// How the caller selected the token.
enum Identity {
    /// The secret itself.
    Secret(Secret),
    /// The name of a saved token.
    Saved(String),
    /// The caller selected nothing.
    Default,
}

impl Selection {
    pub(crate) fn find(common: &CommonArguments) -> Result<Self, ClientError> {
        let configuration = Configuration::find(configuration_path(common)?)?;
        let replaced = replaced_connection(common)?;
        let identity = Identity::find(common)?;
        let selected = choose(common.workspace.as_ref(), "TRASKER_WORKSPACE")?;
        let selected_lane = variable("TRASKER_LANE")?;
        // Without a current directory, the caller can still name everything.
        let location = Location::current().ok();
        let entry = location
            .as_ref()
            .and_then(|location| configuration.entry_for(location))
            .filter(|_| replaced.is_none());
        let lane = selected_lane.or_else(|| lane_of(entry, selected.as_deref()));
        let name = selected.or_else(|| entry.map(|entry| entry.workspace.clone()));
        let workspace = name
            .map(|name| match configuration.workspaces.get(&name) {
                Some(workspace) => Ok((name, workspace)),
                None => Err(ConfigurationError::WorkspaceUnknown {
                    name,
                    known: configuration.names(),
                }),
            })
            .transpose()?;
        let workspace_name = workspace
            .as_ref()
            .filter(|_| replaced.is_none())
            .map(|(name, _)| name.clone());
        let session = choose(common.session.as_ref(), "TRASKER_SESSION")?;
        let configured_mentions = workspace
            .as_ref()
            .and_then(|(_, workspace)| workspace.mentions);
        let time_limit = time_limit(common, workspace.as_ref().map(|(_, workspace)| *workspace))?;

        let (socket, secret) = match (replaced, identity, workspace) {
            // The wrong server could otherwise receive the secret of another.
            (Some(_), Identity::Saved(_) | Identity::Default, _) => {
                return Err(ClientError::TokenRequired);
            }
            (Some(address), Identity::Secret(secret), _) => match socket_of(&address) {
                Ok(socket) => (socket, secret),
                Err(problem) => return Err(ClientError::Connection { address, problem }),
            },
            (None, _, None) => {
                return Err(ClientError::WorkspaceNotSelected {
                    known: configuration.names(),
                });
            }
            (None, identity, Some((name, workspace))) => (
                socket_in(&name, workspace)?,
                identity.secret(&name, workspace)?,
            ),
        };

        Ok(Self {
            workspace: workspace_name,
            socket,
            secret,
            session,
            time_limit,
            configured_mentions,
            idle_limit: idle_limit(common),
            request_id: common.request_id.clone(),
            lane,
        })
    }

    /// Selects a workspace that the client configuration does not need to have
    /// yet. No directory has an effect.
    pub(crate) fn for_workspace(
        common: &CommonArguments,
        name: &str,
        workspace: &ConfiguredWorkspace,
    ) -> Result<Self, ClientError> {
        refuse_replaced_connection(common)?;

        Ok(Self {
            workspace: Some(name.to_owned()),
            socket: socket_in(name, workspace)?,
            secret: Identity::find(common)?.secret(name, workspace)?,
            session: choose(common.session.as_ref(), "TRASKER_SESSION")?,
            time_limit: time_limit(common, Some(workspace))?,
            configured_mentions: workspace.mentions,
            idle_limit: idle_limit(common),
            request_id: common.request_id.clone(),
            lane: None,
        })
    }

    /// The session that `--mine` limits a reply to. Without the flag, there is no
    /// limit.
    pub(crate) fn session_for_mine(&self, is_mine: bool) -> Result<Option<String>, ClientError> {
        if !is_mine {
            return Ok(None);
        }

        match &self.session {
            Some(session) => Ok(Some(session.clone())),
            None => Err(ClientError::SessionRequired),
        }
    }

    /// The maximum number of mentions in the summary. Without one, the server
    /// decides.
    pub(crate) fn mentions(
        &self,
        flag: Option<MentionLimit>,
    ) -> Result<Option<MentionLimit>, ClientError> {
        const VARIABLE: &str = "TRASKER_MENTIONS";

        Ok(match (flag, variable(VARIABLE)?) {
            (Some(limit), _) => Some(limit),
            (None, Some(text)) => {
                Some(
                    text.parse()
                        .map_err(|error: MentionLimitError| ClientError::Variable {
                            variable: VARIABLE,
                            problem: format!("is wrong: {error}"),
                        })?,
                )
            }
            (None, None) => self.configured_mentions,
        })
    }
}

/// The client configuration that the caller names.
pub(crate) fn configuration_path(common: &CommonArguments) -> Result<Option<PathBuf>, ClientError> {
    match &common.config {
        Some(path) => Ok(Some(path.clone())),
        None => Ok(variable("TRASKER_CONFIG")?.map(PathBuf::from)),
    }
}

fn replaced_connection(common: &CommonArguments) -> Result<Option<String>, ClientError> {
    choose(common.connection.as_ref(), "TRASKER_CONNECTION")
}

/// For a command that uses more of the client configuration than its connection.
pub(crate) fn refuse_replaced_connection(common: &CommonArguments) -> Result<(), ClientError> {
    match replaced_connection(common)? {
        Some(_) => Err(ClientError::ConnectionReplaced),
        None => Ok(()),
    }
}

fn time_limit(
    common: &CommonArguments,
    workspace: Option<&ConfiguredWorkspace>,
) -> Result<Duration, ClientError> {
    const VARIABLE: &str = "TRASKER_TIMEOUT";

    let selected = match (common.timeout, variable(VARIABLE)?) {
        (Some(seconds), _) => Some(seconds),
        (None, Some(text)) => Some(text.parse().map_err(|_| ClientError::Variable {
            variable: VARIABLE,
            problem: "is not a number of seconds from 1".to_owned(),
        })?),
        (None, None) => workspace.and_then(|workspace| workspace.timeout),
    };

    Ok(duration(selected))
}

/// Only the flag changes this limit, because the variable and the configuration
/// are for the usual commands.
fn idle_limit(common: &CommonArguments) -> Duration {
    duration(common.timeout)
}

fn duration(seconds: Option<NonZeroU32>) -> Duration {
    Duration::from_secs(seconds.map_or(USUAL_TIME_LIMIT, NonZeroU32::get).into())
}

/// The lane of the directory. The same key in a different workspace is a
/// different lane, so a different workspace gives none.
fn lane_of(entry: Option<&DirectoryEntry>, selected_workspace: Option<&str>) -> Option<String> {
    entry
        .filter(|entry| selected_workspace.is_none_or(|name| name == entry.workspace))
        .and_then(|entry| entry.lane.clone())
}

fn socket_in(name: &str, workspace: &ConfiguredWorkspace) -> Result<PathBuf, ConfigurationError> {
    socket_of(&workspace.connection).map_err(|problem| ConfigurationError::Connection {
        workspace: name.to_owned(),
        address: workspace.connection.clone(),
        problem,
    })
}

impl Identity {
    fn find(common: &CommonArguments) -> Result<Self, ClientError> {
        // `--as` replaces both variables.
        if let Some(name) = &common.saved_token {
            return Ok(Self::Saved(name.clone()));
        }

        match (variable("TRASKER_AS")?, variable("TRASKER_TOKEN")?) {
            (Some(_), Some(_)) => Err(ClientError::TwoIdentities),
            (Some(name), None) => Ok(Self::Saved(name)),
            (None, Some(secret)) => {
                Secret::new(&secret)
                    .map(Self::Secret)
                    .ok_or(ClientError::Variable {
                        variable: "TRASKER_TOKEN",
                        problem: "does not contain a secret".to_owned(),
                    })
            }
            (None, None) => Ok(Self::Default),
        }
    }

    /// Reads the selected secret. If it is missing, the command fails: the
    /// default token never replaces it.
    fn secret(
        self,
        workspace: &str,
        configured: &ConfiguredWorkspace,
    ) -> Result<Secret, ClientError> {
        let name = match self {
            Self::Secret(secret) => return Ok(secret),
            Self::Saved(name) => name,
            Self::Default => configured
                .default_as
                .clone()
                .ok_or_else(|| ConfigurationError::NoDefaultToken(workspace.to_owned()))?,
        };
        let Some(path) = configured.tokens.get(&name) else {
            return Err(ClientError::SavedTokenUnknown {
                workspace: workspace.to_owned(),
                name,
                saved: configured.tokens.keys().cloned().collect(),
            });
        };

        Ok(read_secret(name, path)?)
    }
}

fn read_secret(name: String, path: &Path) -> Result<Secret, ConfigurationError> {
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(source) => {
            return Err(ConfigurationError::TokenFile {
                name,
                path: path.to_owned(),
                source,
            });
        }
    };

    Secret::new(contents.trim_end()).ok_or_else(|| ConfigurationError::TokenContents {
        name,
        path: path.to_owned(),
    })
}

/// The secret of a token. Nothing prints it.
pub(crate) struct Secret(String);

impl Secret {
    /// Accepts only what an HTTP header can contain.
    fn new(text: &str) -> Option<Self> {
        let is_correct = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_graphic());

        is_correct.then(|| Self(text.to_owned()))
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Secret(..)")
    }
}

/// The path of the socket in an address such as `unix:///path/to/socket`.
fn socket_of(address: &str) -> Result<PathBuf, &'static str> {
    if address.starts_with("https://") || address.starts_with("http://") {
        return Err("this version connects only to a server on this computer, with unix://");
    }

    address
        .strip_prefix("unix://")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or("it must be unix:// and an absolute path, such as unix:///path/to/socket")
}

fn choose(flag: Option<&String>, name: &'static str) -> Result<Option<String>, ClientError> {
    match flag {
        Some(value) => Ok(Some(value.clone())),
        None => variable(name),
    }
}

/// Refuses an empty value. A script with a mistake sets one, and the command
/// would then use a different workspace or identity.
fn variable(variable: &'static str) -> Result<Option<String>, ClientError> {
    let wrong = |problem: &str| {
        Err(ClientError::Variable {
            variable,
            problem: problem.to_owned(),
        })
    };

    match env::var(variable) {
        Ok(value) if value.is_empty() => wrong("is empty"),
        Ok(value) => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(env::VarError::NotUnicode(_)) => wrong("is not UTF-8"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_different_workspace_ignores_the_lane_of_the_directory() {
        let entry = DirectoryEntry {
            path: "/shop".into(),
            workspace: "personal".to_owned(),
            lane: Some("SHOP".to_owned()),
        };

        for (selected, lane) in [
            (None, Some("SHOP")),
            (Some("personal"), Some("SHOP")),
            (Some("work"), None),
        ] {
            assert_eq!(lane_of(Some(&entry), selected).as_deref(), lane);
        }

        assert_eq!(lane_of(None, Some("personal")), None);
    }
}
