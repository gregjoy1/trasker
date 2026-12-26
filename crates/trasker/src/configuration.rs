use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
};

use serde::Deserialize;
use thiserror::Error;

/// The client configuration: the connection and the saved tokens of each
/// workspace.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Configuration {
    #[serde(default)]
    pub(crate) workspaces: BTreeMap<String, ConfiguredWorkspace>,
}

/// What the client knows about one workspace. Its name exists only here.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ConfiguredWorkspace {
    pub(crate) connection: String,
    pub(crate) default_as: Option<String>,
    /// The file with the secret of each token.
    #[serde(default)]
    pub(crate) tokens: BTreeMap<String, PathBuf>,
}

impl Configuration {
    /// Reads the file that the caller names, or the usual one. Only the usual
    /// one can be missing.
    pub(crate) fn find(named: Option<PathBuf>) -> Result<Self, ConfigurationError> {
        if let Some(path) = named {
            return Self::read(&path)?.ok_or(ConfigurationError::Missing(path));
        }

        match usual_path() {
            Some(path) => Ok(Self::read(&path)?.unwrap_or_default()),
            None => Ok(Self::default()),
        }
    }

    /// Gives nothing if the file does not exist.
    fn read(path: &Path) -> Result<Option<Self>, ConfigurationError> {
        let contents = match fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(source) => {
                return Err(ConfigurationError::File {
                    path: path.to_owned(),
                    source,
                });
            }
        };

        toml::from_str(&contents)
            .map(Some)
            .map_err(|source| ConfigurationError::Contents {
                path: path.to_owned(),
                source,
            })
    }

    pub(crate) fn names(&self) -> Vec<String> {
        self.workspaces.keys().cloned().collect()
    }
}

/// The XDG rules ignore a path that is not absolute.
fn usual_path() -> Option<PathBuf> {
    let absolute = |value: OsString| Some(PathBuf::from(value)).filter(|path| path.is_absolute());
    let home = || env::var_os("HOME").and_then(absolute);

    env::var_os("XDG_CONFIG_HOME")
        .and_then(absolute)
        .or_else(|| Some(home()?.join(".config")))
        .map(|directory| directory.join("trasker/cli/config.toml"))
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
        "The client configuration has no workspace {name}. It has: {}.",
        known.join(", ")
    )]
    WorkspaceUnknown { name: String, known: Vec<String> },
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
