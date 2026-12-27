use std::{
    fs, io,
    num::NonZeroU32,
    path::{self, Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use trasker_domain::access::{FormatError, WorkspaceName};

use crate::{
    arguments::ServerArguments,
    files::{HomeMissing, SocketPathTooLong, WorkspaceFiles, check_socket_path, store_in},
};

/// The file that tells one server where its data is.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ServerConfiguration {
    pub(crate) data_dir: PathBuf,
    pub(crate) socket: PathBuf,
    snapshots: Snapshots,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshots {
    directory: PathBuf,
    keep: Option<NonZeroU32>,
}

impl ServerConfiguration {
    pub(crate) fn new(data_dir: &Path, socket: &Path, snapshots: &Path) -> Self {
        Self {
            data_dir: data_dir.to_owned(),
            socket: socket.to_owned(),
            snapshots: Snapshots {
                directory: snapshots.to_owned(),
                keep: None,
            },
        }
    }

    /// The contents of the file. It fails for a path that is not UTF-8.
    pub(crate) fn to_toml(&self) -> Result<String, toml::ser::Error> {
        toml::to_string(self)
    }

    pub(crate) fn store(&self) -> PathBuf {
        store_in(&self.data_dir)
    }

    fn read(path: &Path) -> Result<Self, ConfigurationError> {
        let contents = fs::read_to_string(path).map_err(|source| ConfigurationError::File {
            path: path.to_owned(),
            source,
        })?;
        let configuration: Self =
            toml::from_str(&contents).map_err(|source| ConfigurationError::Contents {
                path: path.to_owned(),
                source,
            })?;

        for (key, value) in [
            ("data_dir", &configuration.data_dir),
            ("socket", &configuration.socket),
            ("directory", &configuration.snapshots.directory),
        ] {
            if value.is_relative() {
                return Err(ConfigurationError::RelativePath {
                    path: path.to_owned(),
                    key,
                });
            }
        }

        check_socket_path(&configuration.socket).map_err(ConfigurationError::SocketPathTooLong)?;

        Ok(configuration)
    }
}

/// A workspace that the user named, with the contents of its configuration.
#[derive(Debug)]
pub(crate) struct ConfiguredWorkspace {
    pub(crate) name: WorkspaceName,
    /// The absolute path of the configuration.
    pub(crate) path: PathBuf,
    pub(crate) configuration: ServerConfiguration,
}

impl ConfiguredWorkspace {
    /// Finds the configuration with the flag or the usual place only. The
    /// variable `TRASKER_CONFIG` belongs to the client.
    pub(crate) fn find(arguments: ServerArguments) -> Result<Self, ConfigurationError> {
        let name =
            WorkspaceName::new(arguments.workspace).map_err(ConfigurationError::WorkspaceName)?;
        let path = if let Some(path) = arguments.config {
            path::absolute(&path).map_err(|source| ConfigurationError::File { path, source })?
        } else {
            let usual = WorkspaceFiles::find(&name)?.configuration;

            if !usual.exists() {
                return Err(ConfigurationError::Missing { name, path: usual });
            }

            usual
        };
        let configuration = ServerConfiguration::read(&path)?;

        Ok(Self {
            name,
            path,
            configuration,
        })
    }
}

/// The reason that a command found no correct server configuration.
#[derive(Debug, Error)]
pub(crate) enum ConfigurationError {
    #[error("the workspace name {0}")]
    WorkspaceName(FormatError),
    #[error(transparent)]
    HomeMissing(#[from] HomeMissing),
    #[error(
        "the workspace {name} has no server configuration at {}. \
         trasker-server list shows the workspaces, and trasker-server init makes one",
        path.display()
    )]
    Missing { name: WorkspaceName, path: PathBuf },
    #[error("cannot read the server configuration {}", path.display())]
    File { path: PathBuf, source: io::Error },
    #[error("the server configuration {} is wrong", path.display())]
    Contents {
        path: PathBuf,
        source: toml::de::Error,
    },
    #[error("the server configuration {} is wrong: {key} must be an absolute path", path.display())]
    RelativePath { path: PathBuf, key: &'static str },
    #[error("{0}. Change the socket in the server configuration")]
    SocketPathTooLong(SocketPathTooLong),
}
