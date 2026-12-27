//! Comments and artifacts.

mod artifact;
mod comment;

pub use artifact::{
    Artifact, ArtifactParent, ArtifactUsage, NewArtifact, NewArtifactParent, ReplaceArtifactError,
    StoredArtifact, Uri,
};
pub use comment::{Comment, NewComment, NotAuthor, StoredComment};
