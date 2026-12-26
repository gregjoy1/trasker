//! The contents of the sample workspaces: `docs/design/testing.md`, "Sample
//! workspaces". The tests include this directory by its path.

mod busy;
mod new;
mod past;
mod workspace;

use thiserror::Error;
use trasker_domain::{TextError, Timestamp, access::FormatError};
use trasker_operations::{
    OperationError,
    access::{InitializeError, Initialized},
    fields::Mistakes,
    store::{StoreError, sqlite::StoreLock},
};

use past::{Span, TimeOrder};
use workspace::SampleWorkspace;

/// A workspace with invented contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sample {
    New,
    Busy,
}

impl Sample {
    pub(crate) const ALL: [Self; 2] = [Self::New, Self::Busy];

    /// The name of the sample, and also of its workspace.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Busy => "busy",
        }
    }

    /// Makes the store and all its contents. Every date counts back from the
    /// base time, and only the secrets are random.
    pub(crate) fn make(self, lock: StoreLock, base: Timestamp) -> Result<Initialized, SampleError> {
        let started = match self {
            Self::New => Span::hours(0),
            Self::Busy => busy::STARTED,
        };
        let workspace = SampleWorkspace::create(self.name(), lock, base, started)?;

        match self {
            Self::New => new::fill(&workspace)?,
            Self::Busy => busy::fill(&workspace)?,
        }

        Ok(workspace.into_secrets())
    }
}

/// The reason that a sample is not complete.
#[derive(Debug, Error)]
pub(crate) enum SampleError {
    #[error("a name in the sample {0}")]
    Name(#[from] FormatError),
    #[error("a text in the sample {0}")]
    Text(#[from] TextError),
    #[error(transparent)]
    TimeOrder(#[from] TimeOrder),
    #[error("cannot write a request as JSON")]
    Request(#[from] serde_json::Error),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Initialize(#[from] InitializeError),
    #[error(transparent)]
    Operation(#[from] OperationError),
}

impl From<Mistakes> for SampleError {
    fn from(mistakes: Mistakes) -> Self {
        Self::Operation(mistakes.into())
    }
}
