use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{self, Path, PathBuf},
    process,
};

use crate::configuration::{Configuration, ConfigurationError, read_contents, usual_path};

/// The file of the client configuration, for a command that adds to it. The
/// file can be missing.
#[derive(Debug)]
pub(crate) struct ConfigurationFile {
    pub(crate) path: PathBuf,
    pub(crate) configuration: Configuration,
}

impl ConfigurationFile {
    /// Opens the file that the caller names, or the usual one.
    pub(crate) fn find(named: Option<PathBuf>) -> Result<Self, ConfigurationError> {
        let path = named
            .or_else(usual_path)
            .ok_or(ConfigurationError::HomeMissing)?;
        let path = path::absolute(&path).map_err(|source| ConfigurationError::File {
            path: path.clone(),
            source,
        })?;
        let configuration = match read_contents(&path)? {
            Some(contents) => Configuration::parse(&path, &contents)?,
            None => Configuration::default(),
        };

        Ok(Self {
            path,
            configuration,
        })
    }

    /// Fails if `add` cannot write these additions in the form of the file.
    pub(crate) fn check(&self, additions: &Configuration) -> Result<(), ConfigurationError> {
        self.contents_with(additions).map(|_| ())
    }

    /// Adds to the end of the file. Thus the text and the comments of the user
    /// stay as they are.
    pub(crate) fn add(&self, additions: &Configuration) -> Result<(), ConfigurationError> {
        // Again from the disk: the user can edit the file during the questions.
        let contents = self.contents_with(additions)?;

        replace(&self.path, &contents).map_err(|source| ConfigurationError::Write {
            path: self.path.clone(),
            source,
        })
    }

    fn contents_with(&self, additions: &Configuration) -> Result<String, ConfigurationError> {
        let text = additions.to_toml()?;
        let existing = read_contents(&self.path)?.unwrap_or_default();
        let contents = if existing.trim().is_empty() {
            format!("{existing}{text}")
        } else {
            format!("{}\n\n{text}", existing.trim_end())
        };

        // Some correct files refuse an addition, such as one with an inline
        // `directories = [...]`.
        match Configuration::parse(&self.path, &contents) {
            Ok(_) => Ok(contents),
            Err(_) => Err(ConfigurationError::CannotAdd {
                path: self.path.clone(),
                text,
            }),
        }
    }
}

/// Replaces a file in one step, so no one reads a part of it. A file that is a
/// symbolic link stays one, because many users keep this file elsewhere.
fn replace(path: &Path, contents: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let target = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let temporary = target.with_extension(format!("new-{}", process::id()));
    let result = write_new(&temporary, &target, contents);

    if result.is_err() {
        fs::remove_file(&temporary).ok();
    }

    result
}

fn write_new(temporary: &Path, target: &Path, contents: &str) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temporary)?;

    if let Ok(existing) = fs::metadata(target) {
        file.set_permissions(existing.permissions())?;
    }

    file.write_all(contents.as_bytes())?;
    file.sync_all()?;
    fs::rename(temporary, target)
}
