use serde::Serialize;

/// The JSON body of a reply that is not an error.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Reply<T> {
    /// The object, or the page of a list.
    #[serde(flatten)]
    pub object: T,
    /// Says that the caller sent the same command before, so this one changed
    /// nothing. Only the reply to a repeat has this field.
    #[serde(skip_serializing_if = "is_false")]
    pub repeated: bool,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde gives a reference")]
fn is_false(value: &bool) -> bool {
    !value
}
