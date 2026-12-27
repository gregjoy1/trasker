use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Write},
    path::{self, Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use toml_edit::{DocumentMut, table, value};

use crate::{
    configuration::{Configuration, ConfigurationError, read_contents, usual_path},
    error::ClientError,
};

/// Long for a change that takes milliseconds, and short for a person.
const LOCK_LIMIT: Duration = Duration::from_secs(10);

/// A saved token of one workspace, by its name in the client configuration.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SavedToken<'a> {
    pub(crate) workspace: &'a str,
    pub(crate) name: &'a str,
    /// The file with the secret.
    pub(crate) file: &'a Path,
}

/// The file of the client configuration, for a command that adds to it. The
/// file can be missing.
#[derive(Debug)]
pub(crate) struct ConfigurationFile {
    pub(crate) path: PathBuf,
    pub(crate) configuration: Configuration,
    lock_limit: Duration,
    /// How an error tells the user to try the command again.
    again: &'static str,
}

impl ConfigurationFile {
    /// Opens the file that the caller names, or the usual one. `again` is the
    /// last part of an error, such as `run trasker init again.`
    pub(crate) fn find(
        named: Option<PathBuf>,
        again: &'static str,
    ) -> Result<Self, ConfigurationError> {
        let path = named
            .or_else(usual_path)
            .ok_or(ConfigurationError::HomeMissing)?;
        let path = path::absolute(&path).map_err(|source| ConfigurationError::File {
            path: path.clone(),
            source,
        })?;

        resolve(&path)?;

        let configuration = match read_contents(&path)? {
            Some(contents) => Configuration::parse(&path, &contents)?,
            None => Configuration::default(),
        };

        Ok(Self {
            path,
            configuration,
            lock_limit: LOCK_LIMIT,
            again,
        })
    }

    /// Fails if `add` cannot write these additions in the form of the file, or
    /// if the user made the file read-only.
    pub(crate) fn check(&self, additions: &Configuration) -> Result<(), ConfigurationError> {
        let target = resolve(&self.path)?;
        let existing = read_contents(&target)?.unwrap_or_default();

        self.contents_with(&existing, additions)?;
        check_writable(&target).map_err(|source| self.write_error(source))?;

        Ok(())
    }

    /// Adds to the end of the file. Thus the text and the comments of the user
    /// stay as they are.
    ///
    /// `first` runs when only the last step is left, which can fail only if an
    /// editor changes the file in the meantime. If `first` fails, the file stays
    /// as it is.
    pub(crate) fn add(
        &self,
        additions: &Configuration,
        first: impl FnOnce() -> Result<(), ClientError>,
    ) -> Result<(), ClientError> {
        self.update(
            |existing| Ok(self.contents_with(existing, additions)?),
            first,
        )
    }

    /// Adds the name of a saved token to its workspace. `first` must write its
    /// file. The other text and the comments of the user stay as they are.
    ///
    /// With `replaces`, the name can exist, and then only the file changes.
    pub(crate) fn add_token<T>(
        &self,
        token: &SavedToken<'_>,
        replaces: bool,
        first: impl FnOnce() -> Result<T, ClientError>,
    ) -> Result<T, ClientError> {
        self.update(
            |existing| self.contents_with_token(existing, token, replaces),
            first,
        )
    }

    /// Changes the contents of the file. Each command that writes the file must
    /// use this: it holds the lock from the read to the write, so no command
    /// loses the change of another one. It gives the result of `first`.
    fn update<T>(
        &self,
        change: impl FnOnce(&str) -> Result<String, ClientError>,
        first: impl FnOnce() -> Result<T, ClientError>,
    ) -> Result<T, ClientError> {
        let target = resolve(&self.path)?;
        let directory = target.parent().unwrap_or(&target);

        fs::create_dir_all(directory).map_err(|source| self.write_error(source))?;

        let _lock = self.lock(directory)?;
        let existing = read_contents(&target)?;
        let contents = change(existing.as_deref().unwrap_or_default())?;

        if existing.as_ref() == Some(&contents) {
            return first();
        }

        check_writable(&target).map_err(|source| self.write_error(source))?;

        // The lock permits one name for all processes. Thus a process that was
        // killed leaves a maximum of one file, and the next one replaces it.
        let temporary = target.with_extension("trasker-new");
        let result = write_new(&temporary, &target, &contents)
            .map_err(|source| self.write_error(source).into())
            .and_then(|()| first())
            .and_then(|made| {
                // A text editor does not use the lock.
                if read_contents(&target)? != existing {
                    return Err(self.changed().into());
                }

                fs::rename(&temporary, &target).map_err(|source| self.write_error(source))?;

                Ok(made)
            });

        if result.is_err() {
            fs::remove_file(&temporary).ok();
        }

        result
    }

    /// Locks the directory and not the file, because each change replaces the
    /// file. A separate lock file would stay in a directory of the user.
    fn lock(&self, directory: &Path) -> Result<File, ConfigurationError> {
        let file = File::open(directory).map_err(|source| self.write_error(source))?;
        let start = Instant::now();

        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(TryLockError::Error(source)) => return Err(self.write_error(source)),
                Err(TryLockError::WouldBlock) => {}
            }

            if start.elapsed() > self.lock_limit {
                return Err(ConfigurationError::Locked {
                    path: self.path.clone(),
                    directory: directory.to_owned(),
                    again: self.again,
                });
            }

            thread::sleep(Duration::from_millis(5));
        }
    }

    fn contents_with(
        &self,
        existing: &str,
        additions: &Configuration,
    ) -> Result<String, ConfigurationError> {
        let missing = self.missing_from(existing, additions)?;

        if missing.workspaces.is_empty() && missing.directories.is_empty() {
            return Ok(existing.to_owned());
        }

        let text = missing.to_toml()?;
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
                again: self.again,
            }),
        }
    }

    fn contents_with_token(
        &self,
        existing: &str,
        token: &SavedToken<'_>,
        replaces: bool,
    ) -> Result<String, ClientError> {
        let SavedToken {
            workspace,
            name,
            file,
        } = *token;
        let mut expected = Configuration::parse(&self.path, existing)?;
        let configured = expected
            .workspaces
            .get_mut(workspace)
            .ok_or_else(|| self.changed())?;

        match configured.tokens.get(name) {
            None => {}
            Some(_) if !replaces => {
                return Err(ClientError::SavedTokenExists {
                    workspace: workspace.to_owned(),
                    name: name.to_owned(),
                });
            }
            Some(same) if same == file => return Ok(existing.to_owned()),
            Some(_) => return Err(self.changed().into()),
        }

        let path = file
            .to_str()
            .ok_or_else(|| ConfigurationError::TokenPathNotText(file.to_owned()))?;

        configured.tokens.insert(name.to_owned(), file.to_owned());

        // The library cannot add to each correct form, so compare the result.
        with_token(existing, workspace, name, path)
            .filter(|contents| {
                Configuration::parse(&self.path, contents).is_ok_and(|result| result == expected)
            })
            .ok_or_else(|| {
                let mut tokens = DocumentMut::new();

                tokens["workspaces"][workspace]["tokens"][name] = value(path);

                ConfigurationError::CannotAdd {
                    path: self.path.clone(),
                    text: tokens.to_string(),
                    again: self.again,
                }
                .into()
            })
    }

    /// The additions that another command did not make in the meantime. It
    /// fails if the file now has a different value for one of them.
    fn missing_from(
        &self,
        existing: &str,
        additions: &Configuration,
    ) -> Result<Configuration, ConfigurationError> {
        let current = Configuration::parse(&self.path, existing)?;
        let mut missing = Configuration::default();

        for (name, workspace) in &additions.workspaces {
            match current.workspaces.get(name) {
                Some(same) if same == workspace => {}
                Some(_) => return Err(self.changed()),
                None => {
                    missing.workspaces.insert(name.clone(), workspace.clone());
                }
            }
        }

        for entry in &additions.directories {
            match current.entry_of(&entry.path) {
                Some(same) if same.workspace == entry.workspace && same.lane == entry.lane => {}
                Some(_) => return Err(self.changed()),
                None => missing.directories.push(entry.clone()),
            }
        }

        Ok(missing)
    }

    fn write_error(&self, source: io::Error) -> ConfigurationError {
        ConfigurationError::Write {
            path: self.path.clone(),
            source,
            again: self.again,
        }
    }

    fn changed(&self) -> ConfigurationError {
        ConfigurationError::Changed {
            path: self.path.clone(),
            again: self.again,
        }
    }
}

/// Adds one key to the table of the tokens, and keeps all other text.
fn with_token(existing: &str, workspace: &str, name: &str, path: &str) -> Option<String> {
    let mut document: DocumentMut = existing.parse().ok()?;

    document
        .get_mut("workspaces")?
        .as_table_like_mut()?
        .get_mut(workspace)?
        .as_table_like_mut()?
        .entry("tokens")
        .or_insert_with(table)
        .as_table_like_mut()?
        .insert(name, value(path));

    Some(document.to_string())
}

/// The file behind symbolic links. A change replaces this file, so a link stays
/// one, because many users keep the configuration elsewhere.
fn resolve(path: &Path) -> Result<PathBuf, ConfigurationError> {
    match path.canonicalize() {
        Ok(target) => Ok(target),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if path.is_symlink() {
                Err(ConfigurationError::LinkBroken(path.to_owned()))
            } else {
                Ok(path.to_owned())
            }
        }
        Err(source) => Err(ConfigurationError::File {
            path: path.to_owned(),
            source,
        }),
    }
}

/// Refuses a read-only file, and says if the file exists. A rename needs no
/// permission on the file itself, so it would also replace a read-only one.
pub(crate) fn check_writable(target: &Path) -> io::Result<bool> {
    match OpenOptions::new().write(true).open(target) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Writes a complete file next to the target. A rename then replaces the target
/// in one step, so no one reads a part of it.
fn write_new(temporary: &Path, target: &Path, contents: &str) -> io::Result<()> {
    match fs::remove_file(temporary) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }

    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temporary)?;

    if let Ok(existing) = fs::metadata(target) {
        file.set_permissions(existing.permissions())?;
    }

    file.write_all(contents.as_bytes())?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file_in(directory: &Path) -> ConfigurationFile {
        ConfigurationFile::find(Some(directory.join("config.toml")), "run it again.").unwrap()
    }

    fn entry(file: &ConfigurationFile, lane: &str) -> Configuration {
        let text = format!(
            "[[directories]]\npath = \"/shop\"\nworkspace = \"personal\"\nlane = \"{lane}\"\n"
        );

        Configuration::parse(&file.path, &text).unwrap()
    }

    #[test]
    fn an_edit_during_a_change_stays() {
        let directory = tempfile::tempdir().unwrap();
        let file = file_in(directory.path());

        fs::write(&file.path, "# Old\n").unwrap();

        let result = file.update(
            |existing| Ok(format!("{existing}# From the command\n")),
            || {
                fs::write(&file.path, "# From the editor\n").unwrap();
                Ok(())
            },
        );

        assert!(matches!(
            result,
            Err(ClientError::Configuration(
                ConfigurationError::Changed { .. }
            ))
        ));
        assert_eq!(
            fs::read_to_string(&file.path).unwrap(),
            "# From the editor\n"
        );
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn the_wait_for_the_lock_has_a_limit() {
        let directory = tempfile::tempdir().unwrap();
        let mut file = file_in(directory.path());

        file.lock_limit = Duration::from_millis(20);

        let held = file.lock(directory.path()).unwrap();
        let refused = file.add(&entry(&file, "SHOP"), || panic!("the lane comes too soon"));

        assert!(matches!(
            refused,
            Err(ClientError::Configuration(
                ConfigurationError::Locked { .. }
            ))
        ));

        drop(held);
        file.add(&entry(&file, "SHOP"), || Ok(())).unwrap();
    }

    #[test]
    fn a_failure_before_the_last_step_leaves_the_file_as_it_is() {
        let directory = tempfile::tempdir().unwrap();
        let file = file_in(directory.path());

        fs::write(&file.path, "# Old\n").unwrap();

        let refused = file.add(&entry(&file, "SHOP"), || Err(ClientError::Declined));

        assert!(matches!(refused, Err(ClientError::Declined)));
        assert_eq!(fs::read_to_string(&file.path).unwrap(), "# Old\n");
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_file_that_a_killed_command_left_does_not_stop_the_next_one() {
        let directory = tempfile::tempdir().unwrap();
        let file = file_in(directory.path());

        fs::write(directory.path().join("config.trasker-new"), "[[dir").unwrap();
        file.add(&entry(&file, "SHOP"), || Ok(())).unwrap();

        assert!(fs::read_to_string(&file.path).unwrap().contains("SHOP"));
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn an_addition_never_replaces_a_new_entry_of_another_command() {
        let directory = tempfile::tempdir().unwrap();
        let file = file_in(directory.path());
        let add = |lane| file.add(&entry(&file, lane), || Ok(()));

        add("SHOP").unwrap();

        let before = fs::read_to_string(&file.path).unwrap();

        add("SHOP").unwrap();
        assert!(matches!(
            add("WEB"),
            Err(ClientError::Configuration(
                ConfigurationError::Changed { .. }
            ))
        ));
        assert_eq!(fs::read_to_string(&file.path).unwrap(), before);
    }

    const TOKENS: &str = "# Mine\n[workspaces.personal]\nconnection = \"unix:///s\"   # here\n\n\
                          [workspaces.personal.tokens]\nagent = \"/t/agent\" # the agent\n\n\
                          [[directories]]\npath = \"/shop\"\nworkspace = \"personal\"\n";

    fn mail<'a>() -> SavedToken<'a> {
        SavedToken {
            workspace: "personal",
            name: "mail",
            file: Path::new("/t/mail"),
        }
    }

    #[test]
    fn a_new_saved_token_changes_only_one_line() {
        let directory = tempfile::tempdir().unwrap();
        let file = file_in(directory.path());

        fs::write(&file.path, TOKENS).unwrap();
        file.add_token(&mail(), false, || Ok(())).unwrap();

        assert_eq!(
            fs::read_to_string(&file.path).unwrap(),
            TOKENS.replace("# the agent\n", "# the agent\nmail = \"/t/mail\"\n")
        );
    }

    #[test]
    fn a_token_fits_in_each_form_of_the_configuration() {
        let connection = "connection = \"unix:///s\"";

        for contents in [
            format!("[workspaces.personal]\n{connection}\n"),
            format!("workspaces.personal.{connection}\n"),
            format!("[workspaces]\npersonal = {{ {connection} }}\n"),
            format!("[workspaces.personal]\n{connection}\ntokens = {{ agent = \"/t/agent\" }}\n"),
            format!("[workspaces.personal]\n{connection}\ntokens.agent = \"/t/agent\"\n"),
            format!("[workspaces.personal]\n{connection}\n[workspaces.work]\n{connection}\n"),
        ] {
            let directory = tempfile::tempdir().unwrap();
            let file = file_in(directory.path());

            fs::write(&file.path, &contents).unwrap();
            file.add_token(&mail(), false, || Ok(())).unwrap();

            let result = file_in(directory.path()).configuration;

            assert_eq!(
                result.workspaces["personal"].tokens["mail"],
                Path::new("/t/mail"),
                "{contents}"
            );
        }
    }

    #[test]
    fn only_a_replace_accepts_a_name_that_exists() {
        let directory = tempfile::tempdir().unwrap();
        let file = file_in(directory.path());
        let agent = SavedToken {
            name: "agent",
            file: Path::new("/t/agent"),
            ..mail()
        };

        fs::write(&file.path, TOKENS).unwrap();

        let refused = file.add_token::<()>(&agent, false, || panic!("the token comes too soon"));

        assert!(matches!(refused, Err(ClientError::SavedTokenExists { .. })));

        let mut replaced = false;

        file.add_token(&agent, true, || {
            replaced = true;
            Ok(())
        })
        .unwrap();
        assert!(replaced);
        assert_eq!(fs::read_to_string(&file.path).unwrap(), TOKENS);
    }
}
