use std::{
    collections::HashSet,
    fs::{self, DirBuilder, DirEntry, File, OpenOptions},
    io::{self, Read, Seek, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::SystemTime,
};

use sha2::{Digest, Sha256};
use trasker_domain::{ActorId, UploadId, collaboration::FileHash};
use uuid::Uuid;

use super::{ArtifactStore, StoredFile, Upload, UploadWriter};
use crate::{environment::timestamp, store::StoreError};

/// The end of the name of an upload that is not complete.
const UNFINISHED: &str = "part";

/// Keeps the files in a directory next to the database.
///
/// `files` has the files that artifacts use, and `uploads` all others. The name of
/// each file comes only from identifiers and hashes, and never from a user.
#[derive(Debug)]
pub struct LocalArtifactStore {
    files: PathBuf,
    uploads: PathBuf,
    in_progress: InProgress,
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
            in_progress: InProgress::default(),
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

    fn unfinished(&self, id: UploadId, owner: ActorId) -> PathBuf {
        self.uploads.join(format!("{owner}.{id}.{UNFINISHED}"))
    }

    /// Reads the name of a file in `uploads`. There is none for an upload in
    /// progress, for a file that is already gone, and for a file with a different
    /// form of name, which this program did not make.
    fn stored_upload(&self, entry: &DirEntry) -> io::Result<Option<StoredFile>> {
        let name = entry.file_name();
        let Some((owner, id, end)) = name.to_str().and_then(parse_upload) else {
            return Ok(None);
        };

        if end == UNFINISHED {
            let is_in_progress = self.in_progress.uploads().contains(&id);

            return Ok((!is_in_progress).then_some(StoredFile::Abandoned { id, owner }));
        }

        let Some(hash) = FileHash::parse(end) else {
            return Ok(None);
        };

        match entry.metadata().and_then(|metadata| metadata.modified()) {
            Ok(finished_at) => Ok(Some(StoredFile::Upload {
                upload: Upload { id, owner, hash },
                finished_at: timestamp(finished_at),
            })),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn all_files(&self) -> io::Result<Vec<StoredFile>> {
        let mut files = Vec::new();

        for entry in fs::read_dir(&self.uploads)? {
            files.extend(self.stored_upload(&entry?)?);
        }

        for entry in fs::read_dir(&self.files)? {
            let name = entry?.file_name();

            files.extend(
                name.to_str()
                    .and_then(FileHash::parse)
                    .map(StoredFile::Kept),
            );
        }

        Ok(files)
    }
}

/// The uploads that this process receives now. After a kill, the next process does
/// not have them, so it knows that no one can finish them.
#[derive(Clone, Debug, Default)]
struct InProgress(Arc<Mutex<HashSet<UploadId>>>);

impl InProgress {
    fn uploads(&self) -> MutexGuard<'_, HashSet<UploadId>> {
        // Each change is one call, so a panic never leaves half of one.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Splits a name into the actor, the upload and the rest.
fn parse_upload(name: &str) -> Option<(ActorId, UploadId, &str)> {
    let (owner, rest) = name.split_once('.')?;
    let (id, end) = rest.split_once('.')?;

    Some((
        ActorId::new(Uuid::try_parse(owner).ok()?),
        UploadId::new(Uuid::try_parse(id).ok()?),
        end,
    ))
}

impl ArtifactStore for LocalArtifactStore {
    fn start_upload(
        &self,
        id: UploadId,
        owner: ActorId,
    ) -> Result<Box<dyn UploadWriter>, StoreError> {
        let path = self.unfinished(id, owner);
        let mut in_progress = self.in_progress.uploads();
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .map_err(failed)?;

        in_progress.insert(id);

        Ok(Box::new(LocalUpload {
            id,
            file,
            path,
            hash: Sha256::new(),
            in_progress: self.in_progress.clone(),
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

    fn list(&self) -> Result<Vec<StoredFile>, StoreError> {
        self.all_files().map_err(failed)
    }

    fn remove(&self, file: &StoredFile) -> Result<(), StoreError> {
        let path = match file {
            StoredFile::Abandoned { id, owner } => self.unfinished(*id, *owner),
            StoredFile::Upload { upload, .. } => self.upload(upload),
            StoredFile::Kept(hash) => self.file(*hash),
        };

        match fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(failed(io::Error::new(
                error.kind(),
                format!("cannot remove {}: {error}", path.display()),
            ))),
            _ => Ok(()),
        }
    }
}

struct LocalUpload {
    id: UploadId,
    file: File,
    path: PathBuf,
    hash: Sha256,
    in_progress: InProgress,
}

impl UploadWriter for LocalUpload {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StoreError> {
        self.hash.update(bytes);
        self.file.write_all(bytes).map_err(failed)
    }

    fn finish(mut self: Box<Self>) -> Result<FileHash, StoreError> {
        let received = FileHash::new(self.hash.finalize_reset().into());

        // The clean-up counts from here, also if the last bytes came long before
        // the end of the request.
        self.file.set_modified(SystemTime::now()).map_err(failed)?;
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
        self.in_progress.uploads().remove(&self.id);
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
    fn an_upload_that_ends_long_after_its_last_bytes_is_new() {
        let directory = tempfile::tempdir().unwrap();
        let store = LocalArtifactStore::open(&directory.path().join("store.sqlite3")).unwrap();
        let owner = ActorId::new(Uuid::from_u128(1));
        let upload = store
            .start_upload(UploadId::new(Uuid::from_u128(2)), owner)
            .unwrap();
        let start = timestamp(SystemTime::now());
        let part = fs::read_dir(&store.uploads).unwrap().next().unwrap();

        File::open(part.unwrap().path())
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH)
            .unwrap();
        upload.finish().unwrap();

        let files = store.list().unwrap();

        assert!(
            matches!(files[..], [StoredFile::Upload { finished_at, .. }] if finished_at >= start)
        );
    }

    #[test]
    fn a_file_with_a_different_form_of_name_is_not_in_the_list() {
        let directory = tempfile::tempdir().unwrap();
        let store = LocalArtifactStore::open(&directory.path().join("store.sqlite3")).unwrap();

        for path in [
            store.uploads.join(".DS_Store"),
            store.uploads.join("a.b.part"),
            store.files.join("notes.txt"),
            store.files.join("AB".repeat(32)),
        ] {
            fs::write(path, "").unwrap();
        }

        assert_eq!(store.list().unwrap(), []);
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
