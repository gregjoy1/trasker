//! Sends and gets files. No part of this holds a full file, because one can have
//! 100 MB. The time limit is for the time without data, and not for all of it.

use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    pin::{Pin, pin},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    task::{Context, Poll},
    time::{Duration, Instant},
};

use http_body_util::{BodyExt, Empty};
use hyper::{
    HeaderMap, Response, StatusCode,
    body::{Body, Bytes, Frame, Incoming, SizeHint},
};
use serde_json::{Map, Value};
use tempfile::{Builder, NamedTempFile};
use tokio::time::timeout;
use trasker_domain::collaboration::{FileLimit, FileTooLarge};
use trasker_protocol::{ARTIFACT_CONTENT_PATH, Method, UPLOAD_PATH};

use crate::{
    connection::{Reply, authorized_request, block_on, fill_path, open, read_reply},
    error::ClientError,
    selection::Selection,
};

/// The bytes that the client reads from the disk at one time.
const PART_BYTES: usize = 64 * 1_024;

/// Sends a file. If the reply is lost, this sends the file one more time. That is
/// safe, because the server removes a file that no artifact uses.
pub(crate) fn upload(selection: &Selection, path: &Path) -> Result<Reply, ClientError> {
    match block_on(send_file(selection, path))? {
        Err(ClientError::NoReply(_)) => block_on(send_file(selection, path))?,
        result => result,
    }
}

async fn send_file(selection: &Selection, path: &Path) -> Result<Reply, ClientError> {
    let (file, size) = open_file(path)?;
    let progress = Arc::new(Progress::new());
    let body = FileBody {
        file,
        rest: size,
        progress: Arc::clone(&progress),
    };
    let request = authorized_request(selection, Method::Post, UPLOAD_PATH.to_owned(), body)?;
    let exchange = async {
        let (head, body) = open(selection, request).await?.into_parts();

        read_error_or_reply(selection, &head.headers, body).await
    };
    let result = progress.limit(selection.idle_limit, exchange).await;

    // The client itself stopped, so the server is not the cause.
    if let Some(source) = progress.lock().failure.take() {
        return Err(file_error(path)(source));
    }

    result.unwrap_or_else(|| Err(ClientError::NoReply(selection.socket.clone())))
}

/// Opens only a usual file, because the size of all others is not known.
fn open_file(path: &Path) -> Result<(File, u64), ClientError> {
    if !fs::metadata(path).map_err(file_error(path))?.is_file() {
        return Err(ClientError::NotAFile(path.to_owned()));
    }

    let file = File::open(path).map_err(file_error(path))?;
    let size = file.metadata().map_err(file_error(path))?.len();

    // The server also checks this, but only after it gets a part of the file.
    FileLimit::USUAL
        .check(size)
        .map_err(|FileTooLarge { limit }| ClientError::FileTooLarge {
            limit,
            actual: size,
        })?;

    Ok((file, size))
}

/// Says when the last data moved, and why the client stopped.
struct Progress(Mutex<ProgressState>);

struct ProgressState {
    last: Instant,
    failure: Option<io::Error>,
}

impl Progress {
    fn new() -> Self {
        Self(Mutex::new(ProgressState {
            last: Instant::now(),
            failure: None,
        }))
    }

    fn lock(&self) -> MutexGuard<'_, ProgressState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Gives nothing if no data moves for this time.
    async fn limit<T>(&self, limit: Duration, work: impl Future<Output = T>) -> Option<T> {
        let mut work = pin!(work);

        loop {
            let rest = limit.checked_sub(self.lock().last.elapsed())?;

            if let Ok(result) = timeout(rest, &mut work).await {
                return Some(result);
            }
        }
    }
}

/// The body of an upload. It has exactly the size that the file had at the start.
struct FileBody {
    file: File,
    rest: u64,
    progress: Arc<Progress>,
}

impl FileBody {
    fn read(&mut self) -> io::Result<Bytes> {
        let size = usize::try_from(self.rest).map_or(PART_BYTES, |rest| rest.min(PART_BYTES));
        let mut part = vec![0; size];

        self.file.read_exact(&mut part)?;
        self.rest -= size as u64;

        Ok(part.into())
    }
}

impl Body for FileBody {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, io::Error>>> {
        if self.rest == 0 {
            return Poll::Ready(None);
        }

        let part = self.read();
        let mut progress = self.progress.lock();

        progress.last = Instant::now();

        Poll::Ready(Some(match part {
            Ok(part) => Ok(Frame::data(part)),
            Err(error) => {
                let kind = error.kind();

                progress.failure = Some(error);
                Err(kind.into())
            }
        }))
    }

    fn is_end_stream(&self) -> bool {
        self.rest == 0
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.rest)
    }
}

/// The end of a download that the server did not break off.
pub(crate) enum Download {
    /// The client has the full file, with this number of bytes.
    Complete(u64),
    /// The server gave an error, and no part of the file.
    Refused(Reply),
}

/// Gets the file of an artifact, and gives each part to `save`. An error can come
/// after some parts, so the caller must not show an incomplete file.
pub(crate) fn download(
    selection: &Selection,
    artifact: &str,
    save: impl FnMut(&[u8]) -> Result<(), ClientError>,
) -> Result<Download, ClientError> {
    block_on(get_file(selection, artifact, save))?
}

async fn get_file(
    selection: &Selection,
    artifact: &str,
    mut save: impl FnMut(&[u8]) -> Result<(), ClientError>,
) -> Result<Download, ClientError> {
    let mut values = Map::from_iter([("artifact".to_owned(), Value::from(artifact))]);
    let path = fill_path(ARTIFACT_CONTENT_PATH, &mut values)?;
    let request = authorized_request(selection, Method::Get, path, Empty::<Bytes>::new())?;
    let no_reply = || ClientError::NoReply(selection.socket.clone());
    let response: Response<Incoming> = timeout(selection.idle_limit, open(selection, request))
        .await
        .map_err(|_| no_reply())??;
    let (head, mut body) = response.into_parts();

    if head.status != StatusCode::OK {
        let error = read_error_or_reply(selection, &head.headers, body);

        return timeout(selection.idle_limit, error)
            .await
            .map_err(|_| no_reply())?
            .map(Download::Refused);
    }

    let mut size = 0;

    // The header has the size, so a connection that stops too soon is an error.
    while let Some(frame) = timeout(selection.idle_limit, body.frame())
        .await
        .map_err(|_| no_reply())?
    {
        if let Ok(part) = frame.map_err(|_| no_reply())?.into_data() {
            save(&part)?;
            size += part.len() as u64;
        }
    }

    Ok(Download::Complete(size))
}

async fn read_error_or_reply(
    selection: &Selection,
    headers: &HeaderMap,
    body: Incoming,
) -> Result<Reply, ClientError> {
    let body = body
        .collect()
        .await
        .map_err(|_| ClientError::NoReply(selection.socket.clone()))?
        .to_bytes();

    read_reply(headers, &body)
}

/// A new file for a download. It gets its name only when it is complete, and never
/// replaces a different one.
#[derive(Debug)]
pub(crate) struct NewFile {
    path: PathBuf,
    /// It goes away if nothing saves it.
    temporary: NamedTempFile,
}

impl NewFile {
    pub(crate) fn prepare(path: &Path) -> Result<Self, ClientError> {
        // Also a link that points nowhere.
        if fs::symlink_metadata(path).is_ok() {
            return Err(ClientError::OutputExists(path.to_owned()));
        }

        let directory = match path.parent() {
            Some(directory) if directory != Path::new("") => directory,
            _ => Path::new("."),
        };
        let temporary = Builder::new()
            .prefix(".trasker-download-")
            .suffix(".part")
            .tempfile_in(directory)
            .map_err(file_error(path))?;

        Ok(Self {
            path: path.to_owned(),
            temporary,
        })
    }

    pub(crate) fn write(&mut self, part: &[u8]) -> Result<(), ClientError> {
        self.temporary
            .write_all(part)
            .map_err(file_error(&self.path))
    }

    pub(crate) fn save(self) -> Result<(), ClientError> {
        let Self { path, temporary } = self;

        temporary.as_file().sync_all().map_err(file_error(&path))?;

        match temporary.persist_noclobber(&path) {
            Ok(_) => Ok(()),
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                Err(ClientError::OutputExists(path))
            }
            Err(error) => Err(file_error(&path)(error.error)),
        }
    }
}

fn file_error(path: &Path) -> impl FnOnce(io::Error) -> ClientError {
    let path = path.to_owned();

    move |source| ClientError::File { path, source }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_appears_during_the_download_stays() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("report");
        let mut file = NewFile::prepare(&path).unwrap();

        file.write(b"new").unwrap();
        assert!(!path.exists());
        fs::write(&path, "other").unwrap();
        assert!(matches!(file.save(), Err(ClientError::OutputExists(_))));
        assert_eq!(fs::read(&path).unwrap(), b"other");
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_link_that_points_nowhere_is_not_followed() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("report");

        std::os::unix::fs::symlink(directory.path().join("missing"), &path).unwrap();
        assert!(matches!(
            NewFile::prepare(&path),
            Err(ClientError::OutputExists(_))
        ));
    }

    #[test]
    fn only_time_without_data_reaches_the_limit() {
        let progress = Progress::new();
        let limit = Duration::from_millis(200);
        let moves = async {
            for _ in 0..6 {
                tokio::time::sleep(limit / 4).await;
                progress.lock().last = Instant::now();
            }
        };

        assert_eq!(block_on(progress.limit(limit, moves)).unwrap(), Some(()));

        let stands_still = std::future::pending::<()>();

        assert_eq!(block_on(progress.limit(limit, stands_still)).unwrap(), None);
    }
}
