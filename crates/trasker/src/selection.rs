use std::{
    env, fmt, fs,
    path::{Path, PathBuf},
};

use crate::{
    arguments::CommonArguments,
    configuration::{Configuration, ConfigurationError, ConfiguredWorkspace},
    error::ClientError,
};

/// The server, the identity and the session of one command.
///
/// `docs/design/running.md`, "Client configuration" and "Identity", gives the
/// rules. The client finds each value separately: the flag, the variable, the
/// configuration.
#[derive(Debug)]
pub(crate) struct Selection {
    pub(crate) socket: PathBuf,
    pub(crate) secret: Secret,
    pub(crate) session: Option<String>,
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
        let file = match &common.config {
            Some(path) => Some(path.clone()),
            None => variable("TRASKER_CONFIG")?.map(PathBuf::from),
        };
        let configuration = Configuration::find(file)?;
        let replaced = choose(common.connection.as_ref(), "TRASKER_CONNECTION")?;
        let identity = Identity::find(common)?;
        let workspace = choose(common.workspace.as_ref(), "TRASKER_WORKSPACE")?
            .map(|name| {
                let workspace = configuration.workspaces.get(&name).cloned();

                workspace.map(|found| (name.clone(), found)).ok_or_else(|| {
                    ConfigurationError::WorkspaceUnknown {
                        name,
                        known: configuration.names(),
                    }
                })
            })
            .transpose()?;
        let session = choose(common.session.as_ref(), "TRASKER_SESSION")?;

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
            (None, identity, Some((name, workspace))) => {
                let secret = identity.secret(&name, &workspace)?;
                let socket = socket_of(&workspace.connection).map_err(|problem| {
                    ConfigurationError::Connection {
                        workspace: name,
                        address: workspace.connection,
                        problem,
                    }
                })?;

                (socket, secret)
            }
        };

        Ok(Self {
            socket,
            secret,
            session,
        })
    }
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
                        problem: "does not contain a secret",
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
    let wrong = |problem| Err(ClientError::Variable { variable, problem });

    match env::var(variable) {
        Ok(value) if value.is_empty() => wrong("is empty"),
        Ok(value) => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(env::VarError::NotUnicode(_)) => wrong("is not UTF-8"),
    }
}
