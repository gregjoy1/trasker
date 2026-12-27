use std::{
    fs::{DirBuilder, OpenOptions},
    io::{self, Write},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
};

use tempfile::{Builder, NamedTempFile};

/// The file for the secret of a saved token, before the client knows the secret.
///
/// It is ready before the server makes the token, because no one can read the
/// secret a second time. Only the user of the computer can read the file.
#[derive(Debug)]
pub(crate) struct SecretFile {
    path: PathBuf,
    /// It goes away if nothing saves it.
    temporary: NamedTempFile,
    replaces: bool,
}

impl SecretFile {
    /// Checks that the client can write the file. Without `replaces`, it refuses a
    /// file that exists, because a different configuration can use it.
    pub(crate) fn prepare(path: &Path, replaces: bool) -> io::Result<Self> {
        let path = if replaces {
            // A link stays a link.
            path.canonicalize().unwrap_or_else(|_| path.to_owned())
        } else {
            path.to_owned()
        };

        // A rename needs no permission on the file itself, so it would also
        // replace a read-only one.
        match OpenOptions::new().write(true).open(&path) {
            Ok(_) if !replaces => return Err(io::ErrorKind::AlreadyExists.into()),
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }

        let directory = path.parent().unwrap_or(&path);

        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(directory)?;

        let temporary = Builder::new()
            .prefix(".trasker-new-")
            .tempfile_in(directory)?;

        Ok(Self {
            path,
            temporary,
            replaces,
        })
    }

    /// Writes the secret in one step, so no one reads a part of it.
    pub(crate) fn save(mut self, secret: &str) -> io::Result<()> {
        self.temporary.write_all(secret.as_bytes())?;
        self.temporary.as_file().sync_all()?;

        let saved = if self.replaces {
            self.temporary.persist(&self.path)
        } else {
            self.temporary.persist_noclobber(&self.path)
        };

        saved.map(|_| ()).map_err(|error| error.error)
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::PermissionsExt};

    use super::*;

    #[test]
    fn only_a_replace_changes_a_file_that_exists() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("tokens/mail");
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;

        SecretFile::prepare(&path, false)
            .unwrap()
            .save("one")
            .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "one");
        assert_eq!((mode(&path), mode(path.parent().unwrap())), (0o600, 0o700));

        let refused = SecretFile::prepare(&path, false).unwrap_err();

        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);

        // Dropped, as after an error of the server.
        SecretFile::prepare(&path, true).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "one");

        SecretFile::prepare(&path, true)
            .unwrap()
            .save("two")
            .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "two");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn a_file_that_appears_in_the_meantime_stays() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("mail");
        let file = SecretFile::prepare(&path, false).unwrap();

        fs::write(&path, "other").unwrap();
        assert!(file.save("one").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "other");
    }

    #[test]
    fn a_read_only_file_is_not_replaced() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("mail");

        fs::write(&path, "one").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o400)).unwrap();
        assert!(SecretFile::prepare(&path, true).is_err());
    }
}
