//! The contract of the artifact store. `docs/design/storage.md` gives its rules.

mod clean_up;
mod local;

pub use clean_up::{find_unused, remove_unused};
pub use local::LocalArtifactStore;

use std::io::Read;

use trasker_domain::{ActorId, Timestamp, UploadId, collaboration::FileHash};

use crate::store::StoreError;

/// Holds the contents of the files of one workspace. The hash of a file is its
/// name, so the same contents exist one time.
///
/// Only the write thread can call [`keep`](Self::keep) and [`remove`](Self::remove),
/// so that no other command comes between them and the save of the artifact.
#[expect(
    clippy::missing_errors_doc,
    reason = "each method fails only if the store fails"
)]
pub trait ArtifactStore: Send + Sync {
    /// Starts a new upload. No one can use it before the writer finishes it.
    fn start_upload(
        &self,
        id: UploadId,
        owner: ActorId,
    ) -> Result<Box<dyn UploadWriter>, StoreError>;

    /// The number of bytes in a finished upload that no artifact uses yet. There is
    /// none if a value of `upload` is wrong.
    fn upload_size(&self, upload: &Upload) -> Result<Option<u64>, StoreError>;

    /// Gives a finished upload its permanent place. The upload does not exist after
    /// this. It returns when a power failure cannot remove the file.
    fn keep(&self, upload: &Upload) -> Result<(), StoreError>;

    /// Opens a file that an artifact uses.
    fn read(&self, file: FileHash) -> Result<Box<dyn Read + Send>, StoreError>;

    /// All files, without the uploads in progress. Other calls can change the store
    /// before this returns, so a file can be gone.
    fn list(&self) -> Result<Vec<StoredFile>, StoreError>;

    /// Deletes a file of the list. It succeeds if the file is already gone.
    fn remove(&self, file: &StoredFile) -> Result<(), StoreError>;
}

/// A file in the artifact store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoredFile {
    /// An upload that can never finish, for example after a kill of the server.
    Abandoned {
        /// The identifier of the upload.
        id: UploadId,
        /// The actor that sent the file.
        owner: ActorId,
    },
    /// A finished upload that no artifact uses.
    Upload {
        /// The values that name it.
        upload: Upload,
        /// The time when it became ready for use.
        finished_at: Timestamp,
    },
    /// A file in its permanent place. The data store knows if an artifact uses it.
    Kept(FileHash),
}

/// Receives the contents of one upload. If the caller drops it without `finish`,
/// nothing stays.
pub trait UploadWriter: Send {
    /// Adds the next bytes.
    ///
    /// # Errors
    ///
    /// Fails if the store fails.
    fn write(&mut self, bytes: &[u8]) -> Result<(), StoreError>;

    /// Makes the upload ready for use, and gives its hash. It first checks that the
    /// store has exactly the bytes that it received, and that a power failure cannot
    /// remove them.
    ///
    /// # Errors
    ///
    /// Fails if the store fails.
    fn finish(self: Box<Self>) -> Result<FileHash, StoreError>;
}

/// Names a finished upload. All values must be correct, so an actor cannot use the
/// upload of a different one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Upload {
    /// The identifier that the actor got.
    pub id: UploadId,
    /// The actor that sent the file.
    pub owner: ActorId,
    /// The hash of the contents.
    pub hash: FileHash,
}
