use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::{Map, Value, json};
use trasker_protocol::{API_VERSION, ErrorBody, ErrorClass, ErrorReply};

use super::VERSION;

/// An error that a caller of the HTTP API gets.
#[derive(Debug)]
pub(super) struct ApiError(ErrorBody);

impl ApiError {
    pub(super) fn token_missing() -> Self {
        Self::new(
            ErrorClass::Unauthenticated,
            "token_invalid",
            "The request has no token. Send the header Authorization: Bearer <secret>, \
             or tell a human.",
            [],
        )
    }

    pub(super) fn route_unknown() -> Self {
        Self::new(
            ErrorClass::Invalid,
            "route_unknown",
            "No route has this path and this method. Use one of these: GET /v1/server.",
            [],
        )
    }

    pub(super) fn protocol_mismatch() -> Self {
        Self::new(
            ErrorClass::Refused,
            "protocol_mismatch",
            format!(
                "This server has version {API_VERSION} of the API, and the request is for a \
                 different one. Use trasker and trasker-server of the same version ({VERSION} \
                 for this server), then restart the server."
            ),
            [
                ("server_version", json!(VERSION)),
                ("api_version", json!(API_VERSION)),
            ],
        )
    }

    fn new<const N: usize>(
        class: ErrorClass,
        code: &str,
        message: impl Into<String>,
        details: [(&str, Value); N],
    ) -> Self {
        Self(ErrorBody {
            class,
            code: code.to_owned(),
            message: message.into(),
            details: details
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value))
                .collect::<Map<_, _>>(),
        })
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
