use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
};

use thiserror::Error;
use trasker_domain::access::WorkspaceName;

use crate::files::{HomeMissing, configurations};

/// Prints the name of each workspace with a server configuration in the usual
/// place.
pub(crate) fn list() -> Result<(), ListError> {
    let mut names = names()?;

    names.sort();

    if names.is_empty() {
        return writeln!(
            io::stderr(),
            "No workspace has a server configuration. Make one: trasker-server init <workspace>"
        )
        .map_err(ListError::Terminal);
    }

    for name in names {
        writeln!(io::stdout(), "{name}").map_err(ListError::Terminal)?;
    }

    Ok(())
}

fn names() -> Result<Vec<String>, ListError> {
    let directory = configurations()?;
    let read_error = |source| ListError::Directory {
        path: directory.clone(),
        source,
    };
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(read_error(error)),
    };
    let mut names = Vec::new();

    for entry in entries {
        let file = entry.map_err(read_error)?.file_name();
        let name = file
            .to_str()
            .and_then(|file| file.strip_suffix(".toml"))
            // No command accepts a different name, so it is not a workspace.
            .filter(|name| WorkspaceName::new(*name).is_ok());

        names.extend(name.map(ToOwned::to_owned));
    }

    Ok(names)
}

/// The reason that there is no list.
#[derive(Debug, Error)]
pub(crate) enum ListError {
    #[error(transparent)]
    HomeMissing(#[from] HomeMissing),
    #[error("cannot read {}", path.display())]
    Directory { path: PathBuf, source: io::Error },
    #[error("cannot use the terminal")]
    Terminal(#[source] io::Error),
}
