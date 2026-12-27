//! The contents of the sample workspaces: `docs/design/testing.md`, "Sample
//! workspaces". The tests include this directory by its path.

mod busy;
mod collaboration;
mod copies;
mod large;
mod new;
mod past;
mod workspace;

use thiserror::Error;
use trasker_domain::{TextError, Timestamp, access::FormatError};
use trasker_operations::{
    OperationError,
    access::{InitializeError, Secret},
    fields::Mistakes,
    store::{StoreError, sqlite::StoreLock},
};
use trasker_protocol::NewSecret;

pub(crate) use large::BLOCKS as BLOCKS_OF_LARGE;
use past::{Span, TimeOrder};
use workspace::SampleWorkspace;

/// The secrets of a new sample. No one can read them again.
pub(crate) struct Secrets {
    /// The secret of the workspace admin.
    pub(crate) human: Secret,
    /// The secret of the first agent.
    pub(crate) agent: Secret,
    /// The handle and the secret of each actor that the sample adds.
    pub(crate) added: Vec<(&'static str, NewSecret)>,
}

/// A workspace with invented contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sample {
    New,
    Busy,
    Large,
}

impl Sample {
    pub(crate) const ALL: [Self; 3] = [Self::New, Self::Busy, Self::Large];

    /// The name of the sample, and also of its workspace.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Busy => "busy",
            Self::Large => "large",
        }
    }

    /// Makes the store and all its contents. Every date counts back from the
    /// base time, and only the secrets are random.
    pub(crate) fn make(self, lock: StoreLock, base: Timestamp) -> Result<Secrets, SampleError> {
        let create = |lock, started| SampleWorkspace::create(self.name(), lock, base, started);

        match self {
            Self::New => {
                let workspace = create(lock, Span::hours(0))?;

                new::fill(&workspace)?;

                Ok(workspace.into_secrets())
            }
            Self::Busy => {
                let mut workspace = create(lock, busy::STARTED)?;

                busy::fill(&mut workspace)?;

                Ok(workspace.into_secrets())
            }
            Self::Large => make_large(lock, base, BLOCKS_OF_LARGE),
        }
    }
}

/// Makes the sample `large`, or a smaller one with the first blocks of it.
pub(crate) fn make_large(
    lock: StoreLock,
    base: Timestamp,
    blocks: u32,
) -> Result<Secrets, SampleError> {
    let store = lock.store().to_owned();
    let workspace = SampleWorkspace::create(Sample::Large.name(), lock, base, large::STARTED)?;

    large::start(&workspace)?;

    let after = workspace.last_event()?;

    large::fill(&workspace)?;

    // This closes the store.
    let secrets = workspace.into_secrets();

    copies::add(&store, after, blocks.saturating_sub(1), large::STEP)?;

    Ok(secrets)
}

/// The reason that a sample is not complete.
#[derive(Debug, Error)]
pub(crate) enum SampleError {
    #[error("a name in the sample {0}")]
    Name(#[from] FormatError),
    #[error("a text in the sample {0}")]
    Text(#[from] TextError),
    #[error("the sample has no status {0}")]
    NoStatus(String),
    #[error(transparent)]
    TimeOrder(#[from] TimeOrder),
    #[error("cannot write a request as JSON")]
    Request(#[from] serde_json::Error),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("cannot copy the work: {0}")]
    Copy(#[from] rusqlite::Error),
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
