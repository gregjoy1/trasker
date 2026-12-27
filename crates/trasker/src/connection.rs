use std::{error::Error, io, path::Path};

use http_body_util::{BodyExt, Full};
use hyper::{
    HeaderMap, Request, Response,
    body::{Body, Bytes, Incoming},
    client::conn::http1,
    header::{AUTHORIZATION, CONTENT_TYPE, HOST, HeaderValue},
};
use hyper_util::rt::TokioIo;
use serde_json::{Map, Value};
use tokio::{net::UnixStream, runtime, time::timeout};
use trasker_protocol::{Call, ErrorBody, ErrorClass, ErrorReply, GRANTS_HEADER, Method, NO_GRANTS};
use uuid::Uuid;

use crate::{error::ClientError, selection::Selection};

/// The answer of a server.
#[derive(Debug)]
pub(crate) struct Reply {
    pub(crate) has_no_grants: bool,
    /// The body of the reply, or the error that the server gives.
    pub(crate) result: Result<Value, ErrorBody>,
}

/// Sends one request, and waits for the full reply.
///
/// If the reply to a command is lost, the command could have succeeded. This
/// then sends the same command one more time, and its `request_id` prevents that
/// the server does the work two times. A command that accepts no `request_id` is
/// never sent again.
pub(crate) fn send<C: Call>(selection: &Selection, request: &C) -> Result<Reply, ClientError> {
    let is_command = matches!(C::OPERATION.entry().method, Method::Post);
    let accepts_request_id = C::OPERATION.accepts_request_id();

    if is_command && !accepts_request_id && selection.request_id.is_some() {
        return Err(ClientError::NotRepeatable);
    }

    let request_id = match C::OPERATION.entry().method {
        Method::Get => None,
        Method::Post if !accepts_request_id => None,
        Method::Post => Some(
            selection
                .request_id
                .clone()
                .unwrap_or_else(|| Uuid::now_v7().to_string()),
        ),
    };
    let request = http_request::<C>(selection, request, request_id.as_deref())?;

    block_on(async {
        let first = attempt(selection, request.clone()).await;

        let Err(ClientError::NoReply(_)) = &first else {
            return first;
        };
        let Some(request_id) = request_id else {
            return if is_command {
                Err(ClientError::TokenOutcomeUnknown)
            } else {
                first
            };
        };

        let repeat_error = match attempt(selection, request).await {
            Ok(reply) => match reply.unrelated_error() {
                Some(error) => Some(error.code.clone()),
                None => return Ok(reply),
            },
            Err(_) => None,
        };

        // Nothing here says what became of the first command.
        Err(ClientError::OutcomeUnknown {
            request_id,
            repeat_error,
            read: Box::default(),
        })
    })?
}

/// Runs the network code of one command.
pub(crate) fn block_on<T>(work: impl Future<Output = T>) -> Result<T, ClientError> {
    let runtime = runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(ClientError::Runtime)?;

    Ok(runtime.block_on(work))
}

/// Sends a request one time. `NoReply` says that the server could have received
/// it. The time limit is for the connection and the reply together.
async fn attempt(
    selection: &Selection,
    request: Request<Full<Bytes>>,
) -> Result<Reply, ClientError> {
    let socket = &selection.socket;
    let replied = timeout(selection.time_limit, async {
        let (head, body) = open(selection, request).await?.into_parts();
        let body = body
            .collect()
            .await
            .map_err(|_| ClientError::NoReply(socket.clone()))?;

        Ok::<_, ClientError>((head.headers, body.to_bytes()))
    });
    let (headers, body) = replied
        .await
        .map_err(|_| ClientError::NoReply(socket.clone()))??;

    read_reply(&headers, &body)
}

impl Reply {
    /// The error, if it says nothing about an earlier attempt. The server can give
    /// it before it looks for the `request_id`: it starts, a human revoked the
    /// token, or it has a fault. All other errors come after that, or are the same
    /// for each attempt.
    fn unrelated_error(&self) -> Option<&ErrorBody> {
        self.result
            .as_ref()
            .err()
            .filter(|error| match error.class {
                ErrorClass::Unavailable | ErrorClass::Unauthenticated | ErrorClass::Internal => {
                    true
                }
                ErrorClass::Invalid
                | ErrorClass::Denied
                | ErrorClass::NotFound
                | ErrorClass::Conflict
                | ErrorClass::Refused => false,
            })
    }
}

fn http_request<C: Call>(
    selection: &Selection,
    request: &C,
    request_id: Option<&str>,
) -> Result<Request<Full<Bytes>>, ClientError> {
    let entry = C::OPERATION.entry();
    // Each request type is a struct, so its JSON is an object.
    let Ok(Value::Object(mut values)) = serde_json::to_value(request) else {
        return Err(ClientError::Argument(
            "The command cannot be sent.".to_owned(),
        ));
    };
    let path = fill_path(entry.path, &mut values)?;
    let (address, body) = match entry.method {
        Method::Get => (format!("{path}{}", query(&values)), String::new()),
        Method::Post => {
            if let Some(session) = &selection.session {
                values.insert("session".to_owned(), session.as_str().into());
            }

            if let Some(request_id) = request_id {
                values.insert("request_id".to_owned(), request_id.into());
            }

            (path, Value::Object(values).to_string())
        }
    };

    let mut request = authorized_request(selection, entry.method, address, Full::from(body))?;

    request
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));

    Ok(request)
}

/// Makes a request with the token of the caller.
pub(crate) fn authorized_request<B>(
    selection: &Selection,
    method: Method,
    address: String,
    body: B,
) -> Result<Request<B>, ClientError> {
    Request::builder()
        .method(method.as_str())
        .uri(address)
        .header(HOST, "localhost")
        .header(
            AUTHORIZATION,
            format!("Bearer {}", selection.secret.expose()),
        )
        .body(body)
        // The error could contain the value of a header, so do not print it.
        .map_err(|_| ClientError::Argument("The command cannot be sent.".to_owned()))
}

/// Moves each value that the path names, such as `{task}`, into the path.
///
/// Such a value is an identifier, a key or a handle. The server cannot find a
/// different one, and a `/` in it could select a different route.
pub(crate) fn fill_path(
    path: &str,
    values: &mut Map<String, Value>,
) -> Result<String, ClientError> {
    let parts: Result<Vec<_>, _> = path
        .split('/')
        .map(|part| {
            let Some(name) = part
                .strip_prefix('{')
                .and_then(|part| part.strip_suffix('}'))
            else {
                return Ok(part.to_owned());
            };

            match values.remove(name) {
                Some(Value::String(value)) if is_name_in_path(&value) => Ok(value),
                _ => Err(ClientError::Argument(format!(
                    "The value for the {name} is wrong. Give its key, its handle or its identifier."
                ))),
            }
        })
        .collect();

    parts.map(|parts| parts.join("/"))
}

fn is_name_in_path(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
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

/// Sends a request, and gives the start of the reply. `NoReply` says that the
/// server could have received it.
pub(crate) async fn open<B>(
    selection: &Selection,
    request: Request<B>,
) -> Result<Response<Incoming>, ClientError>
where
    B: Body<Data = Bytes, Error: Into<Box<dyn Error + Send + Sync>>> + Send + 'static,
{
    let socket = &selection.socket;
    let stream = UnixStream::connect(socket)
        .await
        .map_err(|error| connect_error(socket, error))?;
    let exchange = async {
        let (mut sender, connection) = http1::handshake(TokioIo::new(stream)).await?;

        // If the connection ends too soon, the request gets the same error.
        tokio::spawn(connection);

        sender.send_request(request).await
    };

    exchange
        .await
        .map_err(|_: hyper::Error| ClientError::NoReply(socket.clone()))
}

pub(crate) fn read_reply(headers: &HeaderMap, body: &[u8]) -> Result<Reply, ClientError> {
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

    #[test]
    fn a_path_gets_its_values_from_the_request() {
        let mut values = json!({"task": "ENG-1", "status": "Done"});
        let values = values.as_object_mut().unwrap();

        assert_eq!(fill_path("/v1/tasks", values).unwrap(), "/v1/tasks");
        assert_eq!(
            fill_path("/v1/tasks/{task}/set-status", values).unwrap(),
            "/v1/tasks/ENG-1/set-status"
        );
        assert_eq!(*values, *json!({"status": "Done"}).as_object().unwrap());

        for wrong in ["", "..", "ENG-1/create", "ENG-1?a=b", "ENG 1", "ä"] {
            let mut values = json!({"task": wrong});

            assert!(fill_path("/v1/tasks/{task}", values.as_object_mut().unwrap()).is_err());
        }
    }
}
