//! The list of operations, with the request and response types that the server
//! and the clients share.

mod error;
mod server;

pub use error::{ErrorBody, ErrorClass, ErrorReply};
pub use server::ServerState;

/// The version of the HTTP API. It is also the first part of each path, such as
/// `/v1`.
pub const API_VERSION: u32 = 1;

/// The header of each reply that gives the version of the server program.
pub const SERVER_VERSION_HEADER: &str = "trasker-server-version";
