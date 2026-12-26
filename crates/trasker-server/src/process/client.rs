use std::{io, path::Path, time::Duration};

use http_body_util::{BodyExt, Empty};
use hyper::{Request, StatusCode, body::Bytes, client::conn::http1, header::HOST};
use hyper_util::rt::TokioIo;
use rustix::process::Pid;
use thiserror::Error;
use tokio::{net::UnixStream, runtime, time::timeout};
use trasker_operations::store::{StoreError, sqlite::StoreLock};
use trasker_protocol::ServerState;

/// How long a server can take for its reply. A server that starts can accept a
/// connection a little before it answers.
const REPLY_LIMIT: Duration = Duration::from_secs(5);

/// What a server says about itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Answer {
    /// The server of this store does not listen, or it stopped before it
    /// answered.
    Nothing,
    /// The server opens or upgrades its store.
    NotReady,
    Ready,
}

pub(super) fn ask(socket: &Path, store: &Path) -> Result<Answer, ClientError> {
    block_on(async {
        let Some((stream, _)) = connect_to_server(socket, store).await? else {
            return Ok(Answer::Nothing);
        };

        match timeout(REPLY_LIMIT, get_state(stream)).await {
            Ok(Ok((StatusCode::OK, body))) => serde_json::from_slice::<ServerState>(&body)
                .map(|state| {
                    if state.ready {
                        Answer::Ready
                    } else {
                        Answer::NotReady
                    }
                })
                .map_err(|_| ClientError::DifferentServer),
            Ok(Ok(_)) => Err(ClientError::DifferentServer),
            Ok(Err(_)) | Err(_) => Ok(Answer::Nothing),
        }
    })
}

/// The process of the server that uses this store and listens on this socket.
pub(super) fn server_process(socket: &Path, store: &Path) -> Result<Option<Pid>, ClientError> {
    block_on(async {
        let server = connect_to_server(socket, store).await?;

        Ok(server.map(|(_, process)| process))
    })
}

/// Connects only to the server of this store. A different process can listen on
/// the socket, such as the server of a workspace with the same socket path.
///
/// The operating system names the process that listens, and that process must be
/// the owner of the lock. The lock comes second, so the process still ran after
/// the operating system named it.
async fn connect_to_server(
    socket: &Path,
    store: &Path,
) -> Result<Option<(UnixStream, Pid)>, ClientError> {
    let Some(stream) = connect(socket).await? else {
        return Ok(None);
    };
    let process = match stream.peer_cred() {
        Ok(credentials) => credentials
            .pid()
            .and_then(Pid::from_raw)
            .ok_or(ClientError::ProcessUnknown)?,
        // On macOS, the server closed the connection before this call.
        Err(error) if error.kind() == io::ErrorKind::NotConnected => return Ok(None),
        Err(error) => return Err(ClientError::Socket(error)),
    };

    Ok(owns(process, store)?.then_some((stream, process)))
}

/// Says if a process uses the store.
pub(super) fn owns(process: Pid, store: &Path) -> Result<bool, StoreError> {
    let owner = StoreLock::owner(store)?;

    Ok(owner.is_some_and(|owner| i32::try_from(owner) == Ok(process.as_raw_nonzero().get())))
}

fn block_on<T>(work: impl Future<Output = Result<T, ClientError>>) -> Result<T, ClientError> {
    runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(ClientError::Runtime)?
        .block_on(work)
}

/// Connects to any process that listens on the socket.
pub(super) async fn connect(socket: &Path) -> Result<Option<UnixStream>, ClientError> {
    match UnixStream::connect(socket).await {
        Ok(stream) => Ok(Some(stream)),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(ClientError::Socket(error)),
    }
}

async fn get_state(stream: UnixStream) -> Result<(StatusCode, Bytes), hyper::Error> {
    let (mut sender, connection) = http1::handshake(TokioIo::new(stream)).await?;
    let mut request = Request::new(Empty::<Bytes>::new());

    *request.uri_mut() = hyper::Uri::from_static("/v1/server");
    request
        .headers_mut()
        .insert(HOST, hyper::header::HeaderValue::from_static("localhost"));

    // The connection ends with an error if the server stops. The request then
    // gets the same error.
    tokio::spawn(connection);

    let reply = sender.send_request(request).await?;
    let status = reply.status();

    Ok((status, reply.into_body().collect().await?.to_bytes()))
}

/// The reason that a command cannot talk to a server.
#[derive(Debug, Error)]
pub(crate) enum ClientError {
    #[error("cannot start the network code")]
    Runtime(#[source] io::Error),
    #[error("cannot use the socket. A sandbox or a file permission can block it")]
    Socket(#[source] io::Error),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(
        "the server on the socket is not from this version of trasker. \
         Stop it, then start it again"
    )]
    DifferentServer,
    #[error("the operating system does not say which process has the socket")]
    ProcessUnknown,
}
