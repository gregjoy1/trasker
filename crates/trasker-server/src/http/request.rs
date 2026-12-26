use axum::{
    body::{Body, to_bytes},
    http::{HeaderMap, Uri, header::CONTENT_LENGTH},
};
use serde_json::{Map, Value};
use trasker_operations::fields::Fields;
use trasker_protocol::MAX_BODY_BYTES;

use super::{error::ApiError, operations::PathValues};

/// The values in the JSON object of a command.
pub(super) async fn from_body(headers: &HeaderMap, body: Body) -> Result<Fields, ApiError> {
    let size: Option<usize> = headers
        .get(CONTENT_LENGTH)
        .and_then(|size| size.to_str().ok()?.parse().ok());
    let body = to_bytes(body, MAX_BODY_BYTES)
        .await
        // The other cause is a lost connection, and then no one reads the error.
        .map_err(|_| ApiError::body_too_large(size))?;

    serde_json::from_slice(&body)
        .map(Fields::new)
        .map_err(|_| ApiError::body_not_an_object())
}

/// The values in the query of a path. A repeated parameter is a list.
pub(super) fn from_query(query: Option<&str>) -> Fields {
    let mut values = Map::new();

    for (name, value) in form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
        let value = Value::from(value.into_owned());

        match values.get_mut(&*name) {
            None => {
                values.insert(name.into_owned(), value);
            }
            Some(Value::Array(list)) => list.push(value),
            Some(first) => *first = Value::Array(vec![first.take(), value]),
        }
    }

    Fields::from_query(values)
}

/// Adds the values in the path, such as the task in `/v1/tasks/{task}`.
pub(super) fn add_path(fields: &mut Fields, uri: &Uri, path: PathValues) -> Result<(), ApiError> {
    let values = path.map_err(|_| ApiError::route_unknown(uri.path()))?;

    for (name, value) in &values {
        fields.add_from_path(name, value.to_owned());
    }

    Ok(())
}
