use std::collections::BTreeSet;

use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use trasker_operations::{Identifiers, OperationError, RandomIdentifiers, fields::Mistakes};
use trasker_protocol::{
    API_VERSION, ARTIFACT_CONTENT_PATH, ErrorBody, ErrorClass, ErrorReply, MAX_BODY_BYTES, Method,
    Operation, UPLOAD_PATH,
};

use super::VERSION;
use crate::{
    log::{log, with_causes},
    open_store::Failure,
};

/// The routes that are not operations.
const OTHER_ROUTES: [(Method, &str); 3] = [
    (Method::Get, "/v1/server"),
    (Method::Post, UPLOAD_PATH),
    (Method::Get, ARTIFACT_CONTENT_PATH),
];

/// An error that a caller of the HTTP API gets.
#[derive(Debug)]
pub(super) struct ApiError(ErrorBody);

impl ApiError {
    pub(super) fn token_missing() -> Self {
        Self(ErrorBody::new(
            ErrorClass::Unauthenticated,
            "token_invalid",
            "The request has no token. Send the header Authorization: Bearer <secret>, \
             or tell a human.",
        ))
    }

    /// Names the routes of the object in the path. For an unknown object, it
    /// names only the objects, because the list of all routes is long.
    pub(super) fn route_unknown(path: &str) -> Self {
        let all = || {
            Operation::ALL
                .iter()
                .map(|operation| operation.entry())
                .map(|entry| (entry.method, entry.path))
                .chain(OTHER_ROUTES)
        };
        let object = |path: &str| path.split('/').nth(2).unwrap_or_default().to_owned();
        let route = |method: Method, path: &str| format!("{} {path}", method.as_str());
        let requested = object(path);
        let routes: Vec<String> = all()
            .filter(|(_, path)| object(path) == requested)
            .map(|(method, path)| route(method, path))
            .collect();
        let correct = if routes.is_empty() {
            let objects: BTreeSet<String> = all().map(|(_, path)| object(path)).collect();
            let objects = Vec::from_iter(objects);

            format!(
                "Use GET /v1/server, or a route below /v1 for: {}.",
                objects.join(", ")
            )
        } else {
            format!("Use one of these: {}.", routes.join(", "))
        };

        Self(
            ErrorBody::new(
                ErrorClass::Invalid,
                "route_unknown",
                format!("No route has this path and this method. {correct}"),
            )
            .with("routes", routes),
        )
    }

    pub(super) fn protocol_mismatch() -> Self {
        Self(
            ErrorBody::new(
                ErrorClass::Refused,
                "protocol_mismatch",
                format!(
                    "This server has version {API_VERSION} of the API, and the request is for a \
                     different one. Use trasker and trasker-server of the same version ({VERSION} \
                     for this server), then restart the server."
                ),
            )
            .with("server_version", VERSION)
            .with("api_version", API_VERSION),
        )
    }

    pub(super) fn server_not_ready(reason: &str) -> Self {
        Self(ErrorBody::new(
            ErrorClass::Unavailable,
            "server_not_ready",
            format!("The server is not ready, because {reason}. Repeat the command later."),
        ))
    }

    pub(super) fn body_too_large(actual: Option<u64>) -> Self {
        Self(
            ErrorBody::new(
                ErrorClass::Invalid,
                "too_large",
                format!(
                    "The body of the request is above its limit of {MAX_BODY_BYTES} bytes. \
                     Shorten the text, or use an artifact."
                ),
            )
            .with("limit", MAX_BODY_BYTES)
            .with("actual", actual),
        )
    }

    pub(super) fn body_not_complete() -> Self {
        Self(ErrorBody::new(
            ErrorClass::Invalid,
            "invalid_value",
            "The body of the request stopped before its end. Send the file again.",
        ))
    }

    pub(super) fn body_not_an_object() -> Self {
        Self(ErrorBody::new(
            ErrorClass::Invalid,
            "invalid_value",
            "The body of the request must be one JSON object in UTF-8. Correct it.",
        ))
    }

    /// Writes the cause to the log only, and gives the caller its identifier.
    fn internal(cause: &str) -> Self {
        let id = RandomIdentifiers.next();
        let mut body = ErrorBody::internal();

        log(&format!("internal_error {id}: {cause}"));
        body.message = format!("{} It is {id} in the server log.", body.message);

        Self(body.with("id", id.to_string()))
    }
}

impl From<OperationError> for ApiError {
    fn from(error: OperationError) -> Self {
        let body = error.body();

        if body.class == ErrorClass::Internal {
            return Self::internal(&with_causes(&error));
        }

        if let OperationError::Store(error) = &error {
            log(&with_causes(error));
        }

        Self(body)
    }
}

impl From<Mistakes> for ApiError {
    fn from(mistakes: Mistakes) -> Self {
        OperationError::from(mistakes).into()
    }
}

impl From<Failure> for ApiError {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::QueueFull => Self::server_not_ready("too many commands wait"),
            Failure::Panic => Self::internal(&failure.to_string()),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = status(self.0.class);

        (status, Json(ErrorReply { error: self.0 })).into_response()
    }
}

fn status(class: ErrorClass) -> StatusCode {
    match class {
        ErrorClass::Invalid => StatusCode::BAD_REQUEST,
        ErrorClass::Unauthenticated => StatusCode::UNAUTHORIZED,
        ErrorClass::Denied => StatusCode::FORBIDDEN,
        ErrorClass::NotFound => StatusCode::NOT_FOUND,
        ErrorClass::Conflict => StatusCode::CONFLICT,
        ErrorClass::Refused => StatusCode::UNPROCESSABLE_ENTITY,
        ErrorClass::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        ErrorClass::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
    }
}
