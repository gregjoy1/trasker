//! Translates between HTTP and the operations. `docs/design/api.md` gives the
//! form of the requests and replies.

mod error;
mod files;
mod operations;
mod request;
mod token;

use std::sync::{Arc, OnceLock};

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderMap, HeaderName, HeaderValue, Uri},
    middleware::{self, Next},
    response::Response,
    routing::get,
};
use trasker_domain::collaboration::FileLimit;
use trasker_protocol::{API_VERSION, SERVER_VERSION_HEADER, ServerState};

use error::ApiError;
use token::secret_hash;

use crate::open_store::OpenStore;

/// The version of this program.
pub(crate) const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What all requests share.
pub(crate) struct Shared {
    /// Empty until the store is open and upgraded.
    pub(crate) store: OnceLock<OpenStore>,
    /// The maximum size of a file that a client sends.
    pub(crate) file_limit: FileLimit,
}

impl Shared {
    fn store(&self) -> Result<&OpenStore, ApiError> {
        self.store
            .get()
            .ok_or_else(|| ApiError::server_not_ready("it opens or upgrades its store"))
    }
}

pub(crate) fn router(shared: Arc<Shared>) -> Router {
    // A layer applies only to the routes before it, so the layers come last.
    Router::new()
        .route("/v1/server", get(server_state))
        .merge(operations::routes())
        .merge(files::routes())
        .fallback(unknown_route)
        .method_not_allowed_fallback(unknown_route)
        .with_state(shared)
        .layer(middleware::from_fn(check_api_version))
        .layer(middleware::map_response(add_server_version))
}

async fn server_state(State(shared): State<Arc<Shared>>) -> Json<ServerState> {
    Json(ServerState {
        version: VERSION.to_owned(),
        api_version: API_VERSION,
        ready: shared.store.get().is_some(),
    })
}

/// Also needs a token, so `GET /v1/server` is the only exception.
async fn unknown_route(uri: Uri, headers: HeaderMap) -> ApiError {
    match secret_hash(&headers) {
        Ok(_) => ApiError::route_unknown(uri.path()),
        Err(error) => error,
    }
}

/// Comes before the token and the route, because a client of a different version
/// can have different rules for both.
async fn check_api_version(request: Request, next: Next) -> Result<Response, ApiError> {
    let first = request.uri().path().split('/').nth(1).unwrap_or_default();

    if is_different_version(first) {
        return Err(ApiError::protocol_mismatch());
    }

    Ok(next.run(request).await)
}

fn is_different_version(first_part: &str) -> bool {
    first_part.strip_prefix('v').is_some_and(|number| {
        !number.is_empty()
            && number.bytes().all(|byte| byte.is_ascii_digit())
            && number != API_VERSION.to_string()
    })
}

async fn add_server_version(mut response: Response) -> Response {
    response.headers_mut().insert(
        HeaderName::from_static(SERVER_VERSION_HEADER),
        HeaderValue::from_static(VERSION),
    );

    response
}
