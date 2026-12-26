use serde::{Deserialize, Serialize};

/// The reply to `GET /v1/server`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerState {
    /// The version of the program.
    pub version: String,
    /// The version of the HTTP API.
    pub api_version: u32,
    /// Says if the server accepts commands. It is false while the server opens
    /// or upgrades the store.
    pub ready: bool,
}
