use std::path::{Path, PathBuf};

use serde::Serialize;

/// The file that tells one server where its data is.
#[derive(Debug, Serialize)]
pub(crate) struct ServerConfiguration {
    data_dir: PathBuf,
    socket: PathBuf,
    snapshots: Snapshots,
}

#[derive(Debug, Serialize)]
struct Snapshots {
    directory: PathBuf,
}

impl ServerConfiguration {
    pub(crate) fn new(data_dir: &Path, socket: &Path, snapshots: &Path) -> Self {
        Self {
            data_dir: data_dir.to_owned(),
            socket: socket.to_owned(),
            snapshots: Snapshots {
                directory: snapshots.to_owned(),
            },
        }
    }

    /// The contents of the file. It fails for a path that is not UTF-8.
    pub(crate) fn to_toml(&self) -> Result<String, toml::ser::Error> {
        toml::to_string(self)
    }
}
