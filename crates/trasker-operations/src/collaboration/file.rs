//! The contents of files: an upload before its artifact exists, and a download.

use std::{fmt, io::Read};

use trasker_domain::{
    UploadId,
    collaboration::{ArtifactFile, FileLimit},
};
use trasker_protocol as protocol;

use super::{ShowArtifact, artifact::reply};
use crate::{
    Answer, Context, OperationError, Sender,
    artifact_store::UploadWriter,
    fields::{Mistakes, Problem},
};

/// A file that the server receives. If the caller drops it without `finish`,
/// nothing stays.
#[expect(missing_debug_implementations, reason = "the driver does not have it")]
pub struct ReceivedFile {
    id: UploadId,
    writer: Box<dyn UploadWriter>,
    size: u64,
    limit: FileLimit,
}

impl ReceivedFile {
    /// Starts to receive a file. `declared_size` is the size that the sender
    /// promises, if it gives one. Any actor can send a file, because only
    /// `artifact add` shows it to others.
    ///
    /// # Errors
    ///
    /// Refuses a token that is not valid, and a size above the limit.
    pub fn start(
        context: Context<'_>,
        sender: &Sender,
        limit: FileLimit,
        declared_size: Option<u64>,
    ) -> Result<Self, OperationError> {
        let owner = context.actor(sender)?;

        if let Some(size) = declared_size {
            limit
                .check(size)
                .map_err(|error| OperationError::FileTooLarge {
                    error,
                    actual: Some(size),
                })?;
        }

        let id = UploadId::new(context.ids.next());

        Ok(Self {
            id,
            writer: context.artifacts.start_upload(id, owner)?,
            size: 0,
            limit,
        })
    }

    /// Adds the next bytes.
    ///
    /// # Errors
    ///
    /// Refuses the bytes above the limit.
    pub fn write(&mut self, bytes: &[u8]) -> Result<(), OperationError> {
        self.size += bytes.len() as u64;
        self.limit
            .check(self.size)
            .map_err(|error| OperationError::FileTooLarge {
                error,
                // The rest did not arrive, so no one knows the full size.
                actual: None,
            })?;

        Ok(self.writer.write(bytes)?)
    }

    /// Makes the file ready for `artifact add` of the same actor.
    ///
    /// # Errors
    ///
    /// Fails if the store fails.
    pub fn finish(self) -> Result<protocol::Upload, OperationError> {
        let hash = self.writer.finish()?;

        Ok(protocol::Upload {
            id: self.id.as_uuid(),
            size: self.size,
            content_hash: hash.to_string(),
        })
    }
}

/// The attributes and the contents of a file that an artifact uses.
pub struct ArtifactContents {
    /// The attributes.
    pub file: ArtifactFile,
    /// The contents, from their start.
    pub reader: Box<dyn Read + Send>,
}

impl fmt::Debug for ArtifactContents {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.file.fmt(formatter)
    }
}

/// Opens the file of an artifact, for a caller that can show the artifact.
pub fn read_artifact_file(
    context: Context<'_>,
    sender: &Sender,
    request: ShowArtifact,
) -> Answer<ArtifactContents> {
    let mut file = None;
    let shown = context.query(sender, request, |reader, caller, request| {
        let (listed, _permit) = caller.artifact(reader, request.artifact)?;

        file = listed.artifact.file().cloned();

        Ok(reply(&listed)?)
    });

    shown.and_then(|_| {
        let file = file.ok_or_else(|| {
            Mistakes::one(
                "artifact",
                Problem::new("is a link and has no file. Show the artifact to read its link"),
            )
        })?;

        Ok(ArtifactContents {
            reader: context.artifacts.read(file.hash)?,
            file,
        })
    })
}
