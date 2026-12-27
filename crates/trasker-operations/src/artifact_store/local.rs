use std::{
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, Read, Seek, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};
use trasker_domain::{ActorId, UploadId, collaboration::FileHash};

use super::{ArtifactStore, Upload, UploadWriter};
use crate::store::StoreError;

/// Keeps the files in a directory next to the database.
///
/// `files` has the files that artifacts use, and `uploads` all others. The name of
/// each file comes only from identifiers and hashes, and never from a user.
#[derive(Debug)]
pub struct LocalArtifactStore {
    files: PathBuf,
    uploads: PathBuf,
}

impl LocalArtifactStore {
    /// Opens the directory `artifacts` next to the database, and makes it if it does
    /// not exist. A data directory has one database, so two data stores never share
    /// one. The caller must have the lock of the database.
    ///
    /// # Errors
    ///
    /// Fails if the directory cannot be made.
    pub fn open(database: &Path) -> Result<Self, StoreError> {
        let directory = database.with_file_name("artifacts");
        let store = Self {
            files: directory.join("files"),
            uploads: directory.join("uploads"),
        };

        create_directory(&directory)
            .and_then(|()| create_directory(&store.files))
            .and_then(|()| create_directory(&store.uploads))
            .map_err(failed)?;

        Ok(store)
    }

    fn upload(&self, upload: &Upload) -> PathBuf {
        let Upload { id, owner, hash } = upload;

        self.uploads.join(format!("{owner}.{id}.{hash}"))
    }

    fn file(&self, hash: FileHash) -> PathBuf {
        self.files.join(hash.to_string())
    }
}

impl ArtifactStore for LocalArtifactStore {
    fn start_upload(
        &self,
        id: UploadId,
        owner: ActorId,
    ) -> Result<Box<dyn UploadWriter>, StoreError> {
        let path = self.uploads.join(format!("{owner}.{id}.part"));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .map_err(failed)?;

        Ok(Box::new(LocalUpload {
            file,
            path,
            hash: Sha256::new(),
        }))
    }

    fn upload_size(&self, upload: &Upload) -> Result<Option<u64>, StoreError> {
        match fs::metadata(self.upload(upload)) {
            Ok(metadata) => Ok(Some(metadata.len())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(failed(error)),
        }
    }

    /// If the file exists, this replaces it with the same contents. Thus an upload
    /// also repairs a file that the disk damaged.
    fn keep(&self, upload: &Upload) -> Result<(), StoreError> {
        fs::rename(self.upload(upload), self.file(upload.hash))
            .and_then(|()| sync_directory(&self.files))
            .map_err(failed)
    }

    fn read(&self, file: FileHash) -> Result<Box<dyn Read + Send>, StoreError> {
        match File::open(self.file(file)) {
            Ok(file) => Ok(Box::new(file)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Err(StoreError::Damaged(
                format!("the file {file} of an artifact is missing"),
            )),
            Err(error) => Err(failed(error)),
        }
    }
}

struct LocalUpload {
    file: File,
    path: PathBuf,
    hash: Sha256,
}

impl UploadWriter for LocalUpload {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StoreError> {
        self.hash.update(bytes);
        self.file.write_all(bytes).map_err(failed)
    }

    fn finish(mut self: Box<Self>) -> Result<FileHash, StoreError> {
        let received = FileHash::new(self.hash.finalize_reset().into());

        self.file.sync_all().map_err(failed)?;
        self.file.rewind().map_err(failed)?;

        let stored = hash_of(&mut self.file).map_err(failed)?;

        if stored != received {
            return Err(failed(io::Error::other(
                "the disk did not keep the bytes of an upload",
            )));
        }

        fs::rename(&self.path, self.path.with_extension(stored.to_string())).map_err(failed)?;

        Ok(stored)
    }
}

impl Drop for LocalUpload {
    fn drop(&mut self) {
        // After `finish`, no file has this name. If the deletion fails, the file has
        // the name of an upload that is not complete, so no one can use it.
        fs::remove_file(&self.path).ok();
    }
}

fn hash_of(file: &mut File) -> io::Result<FileHash> {
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1_024];

    loop {
        let size = file.read(&mut buffer)?;

        if size == 0 {
            return Ok(FileHash::new(hash.finalize().into()));
        }

        hash.update(&buffer[..size]);
    }
}

/// Makes a private directory, if it does not exist, and waits until its name is on
/// the disk.
fn create_directory(path: &Path) -> io::Result<()> {
    match DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => sync_directory(path.parent().unwrap_or(path)),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

fn sync_directory(path: &Path) -> io::Result<()> {
    File::open(path)?.sync_all()
}

fn failed(error: io::Error) -> StoreError {
    StoreError::Failed(error.into())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use uuid::Uuid;

    use super::*;

    #[test]
    fn a_damaged_upload_is_refused_and_removed() {
        let directory = tempfile::tempdir().unwrap();
        let store = LocalArtifactStore::open(&directory.path().join("store.sqlite3")).unwrap();
        let owner = ActorId::new(Uuid::from_u128(1));
        let mut upload = store
            .start_upload(UploadId::new(Uuid::from_u128(2)), owner)
            .unwrap();
        let uploads = || fs::read_dir(&store.uploads).unwrap();

        upload.write(b"report").unwrap();

        let path = uploads().next().unwrap().unwrap().path();

        fs::write(path, "reporT").unwrap();

        assert!(matches!(upload.finish(), Err(StoreError::Failed(_))));
        assert_eq!(uploads().count(), 0);
    }

    #[test]
    fn only_the_owner_can_read_the_files() {
        let directory = tempfile::tempdir().unwrap();
        let store = LocalArtifactStore::open(&directory.path().join("store.sqlite3")).unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let id = UploadId::new(Uuid::from_u128(2));
        let owner = ActorId::new(Uuid::from_u128(1));
        let writer = store.start_upload(id, owner).unwrap();
        let part = fs::read_dir(&store.uploads).unwrap().next().unwrap();

        assert_eq!(mode(&part.unwrap().path()), 0o600);

        let hash = writer.finish().unwrap();

        store.keep(&Upload { id, owner, hash }).unwrap();

        assert_eq!(mode(&store.file(hash)), 0o600);

        for path in [
            &directory.path().join("artifacts"),
            &store.files,
            &store.uploads,
        ] {
            assert_eq!(mode(path), 0o700);
        }
    }
}
