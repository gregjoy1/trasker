use std::{
    env,
    ffi::OsString,
    fs::{self, DirBuilder, OpenOptions},
    io::{self, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
};

use thiserror::Error;
use trasker_domain::access::WorkspaceName;

/// The size of the path in a socket address, without its last NUL byte.
const MAX_SOCKET_PATH_BYTES: usize = if cfg!(target_os = "macos") { 103 } else { 107 };

/// The name of the database in a data directory.
const STORE: &str = "store.sqlite3";

/// The usual places of the files of one workspace. `docs/design/running.md`
/// lists them.
#[derive(Debug)]
pub(crate) struct WorkspaceFiles {
    pub(crate) directory: PathBuf,
    pub(crate) data: PathBuf,
    pub(crate) store: PathBuf,
    pub(crate) snapshots: PathBuf,
    pub(crate) tokens: PathBuf,
    pub(crate) run: PathBuf,
    pub(crate) socket: PathBuf,
    pub(crate) configuration: PathBuf,
}

impl WorkspaceFiles {
    pub(crate) fn find(workspace: &WorkspaceName) -> Result<Self, HomeMissing> {
        let data_home = base_directory("XDG_DATA_HOME", ".local/share")?;
        let configuration_home = base_directory("XDG_CONFIG_HOME", ".config")?;

        Ok(Self::below(&data_home, &configuration_home, workspace))
    }

    fn below(data_home: &Path, configuration_home: &Path, workspace: &WorkspaceName) -> Self {
        let directory = data_home.join("trasker").join(workspace.as_str());
        let data = directory.join("data");
        let run = directory.join("run");

        Self {
            store: store_in(&data),
            data,
            snapshots: directory.join("snapshots"),
            tokens: directory.join("tokens"),
            socket: run.join("socket"),
            run,
            directory,
            configuration: configurations_below(configuration_home)
                .join(format!("{workspace}.toml")),
        }
    }
}

/// The usual directory of the server configurations.
pub(crate) fn configurations() -> Result<PathBuf, HomeMissing> {
    base_directory("XDG_CONFIG_HOME", ".config").map(|home| configurations_below(&home))
}

fn configurations_below(configuration_home: &Path) -> PathBuf {
    configuration_home.join("trasker/server")
}

pub(crate) fn store_in(data_directory: &Path) -> PathBuf {
    data_directory.join(STORE)
}

pub(crate) fn check_socket_path(socket: &Path) -> Result<(), SocketPathTooLong> {
    let actual = socket.as_os_str().as_bytes().len();

    if actual > MAX_SOCKET_PATH_BYTES {
        return Err(SocketPathTooLong {
            path: socket.to_owned(),
            actual,
        });
    }

    Ok(())
}

/// A base directory of the XDG rules, which ignore a path that is not absolute.
fn base_directory(variable: &str, below_home: &str) -> Result<PathBuf, HomeMissing> {
    let absolute = |value: OsString| Some(PathBuf::from(value)).filter(|path| path.is_absolute());

    if let Some(directory) = env::var_os(variable).and_then(absolute) {
        return Ok(directory);
    }

    env::var_os("HOME")
        .and_then(absolute)
        .map(|home| home.join(below_home))
        .ok_or(HomeMissing)
}

/// Says if anything has this path, also a symbolic link that points nowhere.
pub(crate) fn exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Makes a directory that only the user of the computer can read. It refuses a
/// directory that exists.
pub(crate) fn create_private_directory(path: &Path) -> io::Result<()> {
    DirBuilder::new().mode(0o700).create(path)
}

/// Writes a new file that only the user of the computer can read, and waits
/// until it is on the disk. It refuses a file that exists.
pub(crate) fn write_private_file(path: &Path, contents: &str) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;

    file.write_all(contents.as_bytes())?;
    file.sync_all()
}

/// The environment does not say where the files are.
#[derive(Debug, Error)]
#[error("HOME is not set to an absolute path, so the usual place of the files is not known")]
pub(crate) struct HomeMissing;

/// The operating system cannot make a socket with this path.
#[derive(Debug, Error)]
#[error(
    "the socket path has {actual} bytes, and the maximum is {MAX_SOCKET_PATH_BYTES}: {}",
    path.display()
)]
pub(crate) struct SocketPathTooLong {
    path: PathBuf,
    actual: usize,
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::SocketAddr;

    use super::*;

    #[test]
    fn the_limit_of_the_socket_path_is_that_of_the_operating_system() {
        let name = WorkspaceName::new("personal").unwrap();

        for home_length in 60..100 {
            let home = PathBuf::from(format!("/{}", "a".repeat(home_length)));
            let files = WorkspaceFiles::below(&home, &home, &name);

            assert_eq!(
                check_socket_path(&files.socket).is_ok(),
                SocketAddr::from_pathname(&files.socket).is_ok(),
                "{home_length}"
            );
        }
    }
}
