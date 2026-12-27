use trasker_domain::{Timestamp, collaboration::is_upload_expired};

use super::{ArtifactStore, StoredFile};
use crate::store::{Store, StoreError};

/// Finds the files that no artifact uses and that no command can still need. This
/// changes nothing, so it does not need the write thread.
///
/// # Errors
///
/// Fails if a store fails.
pub fn find_unused(
    store: &dyn Store,
    artifacts: &dyn ArtifactStore,
    now: Timestamp,
) -> Result<Vec<StoredFile>, StoreError> {
    let files = artifacts.list()?;
    let reader = store.reader()?;
    let mut unused = Vec::new();

    for file in files {
        let is_unused = match file {
            StoredFile::Abandoned { .. } => true,
            StoredFile::Upload { finished_at, .. } => is_upload_expired(finished_at, now),
            StoredFile::Kept(hash) => !reader.uses_file(hash)?,
        };

        if is_unused {
            unused.push(file);
        }
    }

    Ok(unused)
}

/// Deletes one file that [`find_unused`] gave, if no command used it since then.
/// Only the write thread can call this.
///
/// # Errors
///
/// Fails if a store fails. The file can then still exist.
pub fn remove_unused(
    store: &dyn Store,
    artifacts: &dyn ArtifactStore,
    file: &StoredFile,
) -> Result<(), StoreError> {
    // While this exists, no command can save an artifact.
    let writer = store.writer()?;

    if let StoredFile::Kept(hash) = file
        && writer.uses_file(*hash)?
    {
        return Ok(());
    }

    // An upload that a command used does not exist, so this needs no check of it.
    artifacts.remove(file)
}
