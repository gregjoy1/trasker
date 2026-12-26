use std::fmt::Display;

use uuid::Uuid;

use crate::{
    caller::Caller,
    store::{Reader, StoreError},
};

/// The reply to a command. Shared code reads it from the object that the
/// command made or changed: directly after the command, and again for each
/// repeat.
pub(crate) trait Reply: Sized {
    /// Identifies the object.
    type Id: Copy + Display + From<Uuid> + Into<Uuid>;

    /// The type of the object in an error.
    const OBJECT: &'static str;

    /// Reads the object as it is now, for this caller. Before a repeat, the
    /// caller can lose its access. Thus this must check what the caller can see.
    /// It gives nothing if the caller must not see that the object exists.
    fn read(reader: &dyn Reader, caller: &Caller, id: Self::Id)
    -> Result<Option<Self>, StoreError>;
}
