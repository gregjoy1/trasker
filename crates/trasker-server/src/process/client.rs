use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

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

/// A server that listens.
#[derive(Debug)]
pub(crate) struct FoundServer {
    pub(super) process: Pid,
    pub(super) socket: PathBuf,
}

/// Finds the server of this store. Its configuration can have a new socket since
/// it started, so the socket that the server wrote in its lock comes first.
pub(super) fn find_server(
    configured: &Path,
    store: &Path,
) -> Result<Option<FoundServer>, ClientError> {
    let written = StoreLock::owner(store)?.and_then(|owner| owner.socket);

    block_on(async {
        for socket in written.as_deref().into_iter().chain([configured]) {
            if let Some((_, process)) = connect_to_server(socket, store).await? {
                return Ok(Some(FoundServer {
                    process,
                    socket: socket.to_owned(),
                }));
            }
        }

        Ok(None)
    })
}

/// Refuses a socket on which a process listens that does not use the store.
pub(super) fn refuse_other_process(socket: &Path, store: &Path) -> Result<(), ClientError> {
    block_on(refuse_listener(socket, store))
}

/// The same inside the server, which uses the store and does not listen yet.
pub(super) async fn refuse_listener(socket: &Path, store: &Path) -> Result<(), ClientError> {
    let Some(stream) = connect(socket).await? else {
        return Ok(());
    };
    let process = process_of(&stream)?.ok_or(ClientError::ProcessUnknown)?;

    if owns(process, store)? {
        return Ok(());
    }

    Err(ClientError::OtherProcess {
        process,
        socket: socket.to_owned(),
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
    let Some(process) = process_of(&stream)? else {
        return Ok(None);
    };

    Ok(owns(process, store)?.then_some((stream, process)))
}

/// The process at the other end, or `None` if it closed the connection.
fn process_of(stream: &UnixStream) -> Result<Option<Pid>, ClientError> {
    match stream.peer_cred() {
        Ok(credentials) => credentials
            .pid()
            .and_then(Pid::from_raw)
            .map(Some)
            .ok_or(ClientError::ProcessUnknown),
        // On macOS, the server closed the connection before this call.
        Err(error) if error.kind() == io::ErrorKind::NotConnected => Ok(None),
        Err(error) => Err(ClientError::Socket(error)),
    }
}

/// Says if a process uses the store.
pub(super) fn owns(process: Pid, store: &Path) -> Result<bool, StoreError> {
    let owner = StoreLock::owner(store)?;

    Ok(owner
        .is_some_and(|owner| i32::try_from(owner.process) == Ok(process.as_raw_nonzero().get())))
}

fn block_on<T>(work: impl Future<Output = Result<T, ClientError>>) -> Result<T, ClientError> {
    runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(ClientError::Runtime)?
        .block_on(work)
}

/// Connects to any process that listens on the socket.
async fn connect(socket: &Path) -> Result<Option<UnixStream>, ClientError> {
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
    #[error(
        "the process {process} listens on the socket {}, and it does not use the store in \
         data_dir. If data_dir changed after the server started, this can be the old server. Then \
         write the old data_dir again, and stop the server before you change it. If it is a \
         different server, select a different socket in the server configuration",
        socket.display()
    )]
    OtherProcess { process: Pid, socket: PathBuf },
    #[error("the operating system does not say which process has the socket")]
    ProcessUnknown,
}
