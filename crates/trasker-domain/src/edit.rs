use std::mem;

use crate::events::Replaced;

/// What a command does with a value that an object does not need.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Edit<T> {
    /// Does not change it.
    #[default]
    Keep,
    /// Gives it this value.
    Set(T),
    /// Removes it.
    Clear,
}

impl<T: Clone + PartialEq> Edit<T> {
    /// Changes the value, and gives the old and the new one if they are
    /// different.
    pub(crate) fn apply(self, value: &mut Option<T>) -> Option<Replaced<Option<T>>> {
        match self {
            Self::Keep => None,
            Self::Set(new) => replace(value, Some(new)),
            Self::Clear => replace(value, None),
        }
    }
}

/// Changes a value that the object always needs, in the same way.
pub(crate) fn replace<T: Clone + PartialEq>(value: &mut T, new: T) -> Option<Replaced<T>> {
    if *value == new {
        return None;
    }

    let old = mem::replace(value, new.clone());

    Some(Replaced { old, new })
}
