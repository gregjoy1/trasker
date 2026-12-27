use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    fs, io,
    num::NonZeroU32,
    path::{Path, PathBuf},
    str::FromStr,
};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use trasker_domain::access::WorkspaceName;
use trasker_protocol::MAX_MENTIONS;

use crate::{directory::Location, error::list};

/// The client configuration: the connection and the saved tokens of each
/// workspace, and the workspace and the lane of each directory.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Configuration {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) workspaces: BTreeMap<String, ConfiguredWorkspace>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) directories: Vec<DirectoryEntry>,
}

/// What the client knows about one workspace. Its name exists only here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ConfiguredWorkspace {
    pub(crate) connection: String,
    pub(crate) default_as: Option<String>,
    /// The time for each reply, in seconds.
    pub(crate) timeout: Option<NonZeroU32>,
    /// The maximum number of mentions in the summary.
    pub(crate) mentions: Option<MentionLimit>,
    /// The file with the secret of each token.
    #[serde(default)]
    pub(crate) tokens: BTreeMap<String, PathBuf>,
}

/// A maximum number of mentions, which the server accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub(crate) struct MentionLimit(u32);

/// The server refuses a larger maximum.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("it must be a number from 0 to {}", MAX_MENTIONS)]
pub(crate) struct MentionLimitError;

impl TryFrom<u32> for MentionLimit {
    type Error = MentionLimitError;

    fn try_from(number: u32) -> Result<Self, MentionLimitError> {
        if number > MAX_MENTIONS {
            return Err(MentionLimitError);
        }

        Ok(Self(number))
    }
}

impl FromStr for MentionLimit {
    type Err = MentionLimitError;

    fn from_str(text: &str) -> Result<Self, MentionLimitError> {
        // A text that is not a number gets the same error as one that is too large.
        text.parse().unwrap_or(u32::MAX).try_into()
    }
}

impl From<MentionLimit> for u32 {
    fn from(limit: MentionLimit) -> Self {
        limit.0
    }
}

/// Connects a directory, and everything below it, to a workspace.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DirectoryEntry {
    pub(crate) path: PathBuf,
    pub(crate) workspace: String,
    /// The key of the lane.
    pub(crate) lane: Option<String>,
}

impl Configuration {
    /// Reads the file that the caller names, or the usual one. Only the usual
    /// one can be missing.
    pub(crate) fn find(named: Option<PathBuf>) -> Result<Self, ConfigurationError> {
        let is_named = named.is_some();
        let Some(path) = named.or_else(usual_path) else {
            return Ok(Self::default());
        };

        match read_contents(&path)? {
            Some(contents) => Self::parse(&path, &contents),
            None if is_named => Err(ConfigurationError::Missing(path)),
            None => Ok(Self::default()),
        }
    }

    /// Reads the contents of the file at `path`.
    pub(crate) fn parse(path: &Path, contents: &str) -> Result<Self, ConfigurationError> {
        let mut configuration: Self =
            toml::from_str(contents).map_err(|source| ConfigurationError::Contents {
                path: path.to_owned(),
                source,
            })?;

        for entry in &mut configuration.directories {
            entry.path = from_home(&entry.path)
                .filter(|path| path.is_absolute())
                .ok_or_else(|| ConfigurationError::DirectoryPath {
                    path: path.to_owned(),
                    directory: entry.path.clone(),
                })?;
        }

        Ok(configuration)
    }

    /// The contents of a file. It fails for a path that is not UTF-8.
    pub(crate) fn to_toml(&self) -> Result<String, ConfigurationError> {
        toml::to_string(self).map_err(ConfigurationError::NotText)
    }

    pub(crate) fn names(&self) -> Vec<String> {
        self.workspaces.keys().cloned().collect()
    }

    /// The entry that selects the workspace and the lane in a place. The
    /// longest path wins, and entries are never merged.
    pub(crate) fn entry_for(&self, location: &Location) -> Option<&DirectoryEntry> {
        let entries: Vec<_> = self
            .directories
            .iter()
            .map(|entry| (entry.resolved_path(), entry))
            .collect();

        location.paths().iter().find_map(|place| {
            entries
                .iter()
                .filter(|(path, _)| place.starts_with(path))
                .max_by_key(|(path, _)| path.components().count())
                .map(|(_, entry)| *entry)
        })
    }

    /// The entry for exactly this directory.
    pub(crate) fn entry_of(&self, directory: &Path) -> Option<&DirectoryEntry> {
        self.directories
            .iter()
            .find(|entry| entry.resolved_path() == directory)
    }
}

impl DirectoryEntry {
    /// The path without symbolic links. A path that does not exist, or that a
    /// sandbox hides, stays as it is.
    fn resolved_path(&self) -> PathBuf {
        self.path
            .canonicalize()
            .unwrap_or_else(|_| self.path.clone())
    }
}

impl ConfiguredWorkspace {
    /// Looks for the socket and the tokens that `trasker-server init` makes.
    /// The socket exists only while the server runs.
    pub(crate) fn in_usual_place(name: &str) -> Result<Option<Self>, ConfigurationError> {
        // Another name could be a path to a different place.
        let (Ok(_), Some(workspaces)) = (WorkspaceName::new(name), usual_workspaces()) else {
            return Ok(None);
        };
        let workspace = workspaces.join(name);
        let mut tokens = BTreeMap::new();

        for token in ["agent", "human"] {
            let path = workspace.join("tokens").join(token);
            // A sandbox can hide a token, and the entry is still correct.
            let exists = path.try_exists().unwrap_or(true);

            if exists {
                tokens.insert(token.to_owned(), path);
            }
        }

        if !tokens.contains_key("agent") {
            return Ok(None);
        }

        let socket = workspace.join("run/socket");
        let connection = socket
            .to_str()
            .map(|socket| format!("unix://{socket}"))
            .ok_or_else(|| ConfigurationError::SocketNotText(socket.clone()))?;

        Ok(Some(Self {
            connection,
            default_as: Some("agent".to_owned()),
            timeout: None,
            mentions: None,
            tokens,
        }))
    }
}

/// The usual file for the secret of a new saved token.
pub(crate) fn usual_token_file(workspace: &str, name: &str) -> Result<PathBuf, ConfigurationError> {
    let no_directory = |problem| ConfigurationError::NoTokenDirectory {
        workspace: workspace.to_owned(),
        problem,
    };

    // Another name could be a path to a different place.
    if WorkspaceName::new(workspace).is_err() {
        return Err(no_directory(
            "its local name must start with a lowercase letter, and have only lowercase letters, \
             digits and single hyphens",
        ));
    }

    let workspaces =
        usual_workspaces().ok_or_else(|| no_directory("HOME is not an absolute path"))?;

    Ok(workspaces.join(workspace).join("tokens").join(name))
}

/// The names of the workspaces in the usual place. A place that no one can read
/// has none, because the names are only a help.
pub(crate) fn usual_workspace_names() -> Vec<String> {
    let entries = usual_workspaces().and_then(|path| fs::read_dir(path).ok());

    entries
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| matches!(ConfiguredWorkspace::in_usual_place(name), Ok(Some(_))))
        .collect()
}

/// Gives nothing if the file does not exist.
pub(crate) fn read_contents(path: &Path) -> Result<Option<String>, ConfigurationError> {
    match fs::read_to_string(path) {
        Ok(contents) => Ok(Some(contents)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(ConfigurationError::File {
            path: path.to_owned(),
            source,
        }),
    }
}

pub(crate) fn usual_path() -> Option<PathBuf> {
    base_directory("XDG_CONFIG_HOME", ".config").map(|home| home.join("trasker/cli/config.toml"))
}

fn usual_workspaces() -> Option<PathBuf> {
    base_directory("XDG_DATA_HOME", ".local/share").map(|home| home.join("trasker"))
}

fn base_directory(variable: &str, below_home: &str) -> Option<PathBuf> {
    env::var_os(variable)
        .and_then(absolute)
        .or_else(|| Some(home()?.join(below_home)))
}

/// Replaces a `~` at the start of a path. It gives nothing without a home.
fn from_home(path: &Path) -> Option<PathBuf> {
    match path.strip_prefix("~") {
        Ok(below) => home().map(|home| home.join(below)),
        Err(_) => Some(path.to_owned()),
    }
}

fn home() -> Option<PathBuf> {
    env::var_os("HOME").and_then(absolute)
}

/// The XDG rules ignore a path that is not absolute.
fn absolute(value: OsString) -> Option<PathBuf> {
    Some(PathBuf::from(value)).filter(|path| path.is_absolute())
}

/// The reason that the client configuration does not give a value.
#[derive(Debug, Error)]
pub(crate) enum ConfigurationError {
    #[error(
        "The client configuration {} does not exist. The client does not use a different one.",
        .0.display()
    )]
    Missing(PathBuf),
    #[error("Cannot read the client configuration {}: {source}.", path.display())]
    File { path: PathBuf, source: io::Error },
    #[error("The client configuration {} is wrong: {source}", path.display())]
    Contents {
        path: PathBuf,
        source: toml::de::Error,
    },
    #[error(
        "The client configuration has no workspace {name}. {}",
        list("It has", known)
    )]
    WorkspaceUnknown { name: String, known: Vec<String> },
    #[error(
        "The client configuration {} is wrong: the directory {} must be an absolute path, or \
         start with ~/.",
        path.display(), directory.display()
    )]
    DirectoryPath { path: PathBuf, directory: PathBuf },
    #[error(
        "The workspace {0} is not in the client configuration, and not in the usual place. Make \
         it with trasker-server init {0}."
    )]
    WorkspaceMissing(String),
    #[error("This computer has no workspace yet. Make one with trasker-server init <workspace>.")]
    NoWorkspaces,
    #[error(
        "HOME is not an absolute path, so there is no usual client configuration. Give --config."
    )]
    HomeMissing,
    #[error("A path for the client configuration is not UTF-8 text: {0}.")]
    NotText(#[source] toml::ser::Error),
    #[error("The path of the socket {} is not UTF-8 text.", .0.display())]
    SocketNotText(PathBuf),
    #[error(
        "Cannot add to the client configuration {} in its current form, so nothing changed. Write \
         its workspaces, tokens and directories as tables, such as [[directories]], then {again} It \
         adds this:\n\n{text}",
        path.display()
    )]
    CannotAdd {
        path: PathBuf,
        text: String,
        again: &'static str,
    },
    #[error(
        "Cannot write the client configuration {}: {source}. Correct this, then {again}",
        path.display()
    )]
    Write {
        path: PathBuf,
        source: io::Error,
        again: &'static str,
    },
    #[error(
        "The client configuration {} is a symbolic link to a file that does not exist. Make that \
         file, or remove the link.",
        .0.display()
    )]
    LinkBroken(PathBuf),
    #[error(
        "Cannot write the client configuration {}: another program keeps a lock on the directory \
         {}. Wait for that program or stop it, then {again}",
        path.display(), directory.display()
    )]
    Locked {
        path: PathBuf,
        directory: PathBuf,
        again: &'static str,
    },
    #[error(
        "The client configuration {} changed during this command, so the command did not write \
         it. Read the file, then {again}",
        path.display()
    )]
    Changed { path: PathBuf, again: &'static str },
    #[error("A new saved token of the workspace {workspace} has no place for its file: {problem}.")]
    NoTokenDirectory {
        workspace: String,
        problem: &'static str,
    },
    #[error("The path {} for a saved token is not UTF-8 text.", .0.display())]
    TokenPathNotText(PathBuf),
    #[error(
        "The file {} exists, but the client configuration has no saved token {name}. A different \
         configuration can use the file, so nothing changed. Select a different name.",
        path.display()
    )]
    TokenFileExists { name: String, path: PathBuf },
    #[error(
        "Cannot write the file {} for the saved token {name}: {source}. Correct this, then run the \
         command again.",
        path.display()
    )]
    TokenFileWrite {
        name: String,
        path: PathBuf,
        source: io::Error,
    },
    #[error("The connection {address} of the workspace {workspace} is wrong: {problem}.")]
    Connection {
        workspace: String,
        address: String,
        problem: &'static str,
    },
    #[error("The workspace {0} has no default_as. Select a saved token with --as.")]
    NoDefaultToken(String),
    #[error("Cannot read the saved token {name} from {}: {source}.", path.display())]
    TokenFile {
        name: String,
        path: PathBuf,
        source: io::Error,
    },
    #[error("The file {} of the saved token {name} does not contain a secret.", path.display())]
    TokenContents { name: String, path: PathBuf },
}
