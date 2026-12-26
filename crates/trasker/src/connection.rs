use std::{io, path::Path, time::Duration};

use http_body_util::{BodyExt, Full};
use hyper::{
    HeaderMap, Request,
    body::Bytes,
    client::conn::http1,
    header::{AUTHORIZATION, CONTENT_TYPE, HOST},
};
use hyper_util::rt::TokioIo;
use serde_json::{Map, Value};
use tokio::{net::UnixStream, runtime, time::timeout};
use trasker_protocol::{Call, ErrorBody, ErrorReply, GRANTS_HEADER, Method, NO_GRANTS};

use crate::{error::ClientError, selection::Selection};

/// The time for the full reply.
const TIME_LIMIT: Duration = Duration::from_secs(30);

/// The answer of a server.
#[derive(Debug)]
pub(crate) struct Reply {
    pub(crate) has_no_grants: bool,
    /// The body of the reply, or the error that the server gives.
    pub(crate) result: Result<Value, ErrorBody>,
}

/// Sends one request, and waits for the full reply.
pub(crate) fn send<C: Call>(selection: &Selection, request: &C) -> Result<Reply, ClientError> {
    let method = C::OPERATION.entry().method;
    let request = http_request::<C>(selection, request)?;
    let socket = &selection.socket;

    runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(ClientError::Runtime)?
        .block_on(async {
            let stream = timeout(TIME_LIMIT, UnixStream::connect(socket))
                .await
                .map_err(|_| ClientError::NoReply(socket.clone()))?
                .map_err(|error| connect_error(socket, error))?;

            match timeout(TIME_LIMIT, exchange(stream, request)).await {
                Ok(Ok((headers, body))) => read_reply(&headers, &body),
                // A query changes nothing, so its outcome is not important.
                Ok(Err(_)) | Err(_) => Err(match method {
                    Method::Get => ClientError::NoReply(socket.clone()),
                    Method::Post => ClientError::OutcomeUnknown,
                }),
            }
        })
}

fn http_request<C: Call>(
    selection: &Selection,
    request: &C,
) -> Result<Request<Full<Bytes>>, ClientError> {
    let entry = C::OPERATION.entry();
    // Each request type is a struct, so its JSON is an object.
    let Ok(Value::Object(mut values)) = serde_json::to_value(request) else {
        return Err(ClientError::Argument(
            "The command cannot be sent.".to_owned(),
        ));
    };
    let (address, body) = match entry.method {
        Method::Get => (format!("{}{}", entry.path, query(&values)), String::new()),
        Method::Post => {
            if let Some(session) = &selection.session {
                values.insert("session".to_owned(), session.as_str().into());
            }

            (entry.path.to_owned(), Value::Object(values).to_string())
        }
    };

    Request::builder()
        .method(entry.method.as_str())
        .uri(address)
        .header(HOST, "localhost")
        .header(CONTENT_TYPE, "application/json")
        .header(
            AUTHORIZATION,
            format!("Bearer {}", selection.secret.expose()),
        )
        .body(Full::from(body))
        // The error could contain the value of a header, so do not print it.
        .map_err(|_| ClientError::Argument("The command cannot be sent.".to_owned()))
}

/// The query of a path. It repeats the name of a list for each of its values,
/// and leaves out each empty value.
fn query(values: &Map<String, Value>) -> String {
    let mut query = form_urlencoded::Serializer::new(String::new());

    for (name, value) in values {
        let list = match value {
            Value::Array(list) => list.as_slice(),
            single => std::slice::from_ref(single),
        };

        for value in list {
            match value {
                Value::Null => {}
                Value::String(text) => {
                    query.append_pair(name, text);
                }
                other => {
                    query.append_pair(name, &other.to_string());
                }
            }
        }
    }

    match query.finish() {
        empty if empty.is_empty() => empty,
        query => format!("?{query}"),
    }
}

fn connect_error(socket: &Path, error: io::Error) -> ClientError {
    let socket = socket.to_owned();

    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => {
            ClientError::ServerUnreachable(socket)
        }
        // `EPERM` and `EACCES`
        io::ErrorKind::PermissionDenied => ClientError::ConnectionBlocked(socket),
        _ => ClientError::Socket {
            socket,
            source: error,
        },
    }
}

async fn exchange(
    stream: UnixStream,
    request: Request<Full<Bytes>>,
) -> Result<(HeaderMap, Bytes), hyper::Error> {
    let (mut sender, connection) = http1::handshake(TokioIo::new(stream)).await?;

    // If the connection ends too soon, the request gets the same error.
    tokio::spawn(connection);

    let (head, body) = sender.send_request(request).await?.into_parts();

    Ok((head.headers, body.collect().await?.to_bytes()))
}

fn read_reply(headers: &HeaderMap, body: &[u8]) -> Result<Reply, ClientError> {
    let body: Value = serde_json::from_slice(body).map_err(|_| ClientError::ReplyNotKnown)?;
    // No reply to a successful operation has this field.
    let result = if body.get("error").is_some() {
        let ErrorReply { error } =
            serde_json::from_value(body).map_err(|_| ClientError::ReplyNotKnown)?;

        Err(error)
    } else {
        Ok(body)
    };

    Ok(Reply {
        has_no_grants: headers
            .get(GRANTS_HEADER)
            .is_some_and(|value| value == NO_GRANTS),
        result,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_query_has_each_value_that_is_not_empty() {
        for (values, expected) in [
            (json!({}), ""),
            (json!({"after": null}), ""),
            (
                json!({"after": "a b&c", "lane": ["SHOP", "ENG"], "limit": 5, "label": []}),
                "?after=a+b%26c&lane=SHOP&lane=ENG&limit=5",
            ),
        ] {
            assert_eq!(query(values.as_object().unwrap()), expected);
        }
    }
}
