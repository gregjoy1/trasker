use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The JSON body of a reply that is an error.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorReply {
    /// The error.
    pub error: ErrorBody,
}

/// What failed, and what the caller does next.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    /// The group of the error.
    pub class: ErrorClass,
    /// The exact reason. It is text, because a newer server can send a code
    /// that this program does not know.
    pub code: String,
    /// Says what happened and what to do next.
    pub message: String,
    /// Facts for programs.
    pub details: Map<String, Value>,
}

/// Tells the caller what to do. `docs/design/errors.md` gives the classes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorClass {
    /// The command is wrong.
    Invalid,
    /// The token is not accepted.
    Unauthenticated,
    /// The level of the caller is too low.
    Denied,
    /// The object does not exist, or the caller cannot read it.
    NotFound,
    /// Another caller changed something first.
    Conflict,
    /// A rule stops the command.
    Refused,
    /// There is no usable answer now.
    Unavailable,
    /// A fault in trasker.
    Internal,
}
