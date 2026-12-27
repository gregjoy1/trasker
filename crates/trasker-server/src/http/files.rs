//! Receives and sends the files of artifacts. Their bodies are not JSON, and they
//! can be large, so no part of this holds a full file.

use std::{
    io::{self, Read},
    sync::Arc,
};

use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{RawQuery, State},
    http::{
        HeaderMap, HeaderValue, Uri,
        header::{CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS},
    },
    response::{IntoResponse, Response},
    routing::{get, post},
};
use http_body_util::{BodyExt, channel::Channel};
use trasker_domain::collaboration::{ArtifactFile, FileName, MediaType};
use trasker_operations::{
    Sender,
    collaboration::{ArtifactContents, ReceivedFile, read_artifact_file},
};
use trasker_protocol::{ARTIFACT_CONTENT_PATH, Operation, UPLOAD_PATH, Upload};

use super::{
    Shared,
    error::ApiError,
    operations::{PathValues, context, respond},
    request,
    token::secret_hash,
};
use crate::{log::log, open_store::run_blocking};

/// The bytes that the server reads from the disk at one time.
const PART_BYTES: u64 = 64 * 1_024;

const UNKNOWN_TYPE: HeaderValue = HeaderValue::from_static("application/octet-stream");

pub(super) fn routes() -> Router<Arc<Shared>> {
    Router::new()
        .route(UPLOAD_PATH, post(upload))
        .route(ARTIFACT_CONTENT_PATH, get(download))
}

/// Writes the body to a file. The write thread has no work before `artifact add`,
/// so a slow sender delays no one.
async fn upload(
    State(shared): State<Arc<Shared>>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    mut body: Body,
) -> Result<Json<Upload>, ApiError> {
    let sender = Sender::of_query(secret_hash(&headers)?);

    request::from_query(query.as_deref()).read_nothing()?;

    let limit = shared.file_limit;
    let size = request::declared_size(&headers);
    let mut file = shared
        .store()?
        .read(move |store, artifacts| {
            ReceivedFile::start(context(store, artifacts), &sender, limit, size)
        })
        .await??;

    while let Some(frame) = body.frame().await {
        // Without its end, this drops the file, which removes it.
        let frame = frame.map_err(|_| ApiError::body_not_complete())?;

        if let Ok(bytes) = frame.into_data() {
            file = run_blocking(move || file.write(&bytes).map(|()| file)).await??;
        }
    }

    Ok(Json(run_blocking(move || file.finish()).await??))
}

async fn download(
    State(shared): State<Arc<Shared>>,
    uri: Uri,
    path: PathValues,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Result<Response, ApiError> {
    let sender = Sender::of_query(secret_hash(&headers)?);
    let mut fields = request::from_query(query.as_deref());

    request::add_path(&mut fields, Operation::ArtifactShow, &uri, path)?;

    let request = fields.read()?;
    let answer = shared
        .store()?
        .read(move |store, artifacts| {
            read_artifact_file(context(store, artifacts), &sender, request)
        })
        .await?;

    Ok(respond(answer, |ArtifactContents { file, reader }, _| {
        (headers_of(&file), parts_of(reader)).into_response()
    }))
}

/// The user must save the file, and a browser never shows it as a page.
fn headers_of(file: &ArtifactFile) -> HeaderMap {
    HeaderMap::from_iter([
        (CONTENT_TYPE, content_type(&file.media_type)),
        (CONTENT_LENGTH, file.size.into()),
        (CONTENT_DISPOSITION, disposition(&file.name)),
        (X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
    ])
}

/// No one checked the type, and a header cannot carry each text.
fn content_type(media_type: &MediaType) -> HeaderValue {
    HeaderValue::from_str(media_type.as_str()).unwrap_or(UNKNOWN_TYPE)
}

/// Gives the last part of the name, because a name from outside can be a path. The
/// form with `*` permits each character of Unicode (RFC 8187).
fn disposition(name: &FileName) -> HeaderValue {
    let last = name.as_str().rsplit(['/', '\\']).next().unwrap_or_default();
    let last = if ["", ".", ".."].contains(&last) {
        "file"
    } else {
        last
    };
    let encoded: String = last
        .bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect();
    let value = format!("attachment; filename*=UTF-8''{encoded}");

    // It has only ASCII letters, digits and signs, so this never fails.
    HeaderValue::from_str(&value).unwrap_or(HeaderValue::from_static("attachment"))
}

/// Reads the next part only when the client took the last one.
fn parts_of(mut reader: Box<dyn Read + Send>) -> Body {
    let (mut sender, body) = Channel::new(1);

    tokio::spawn(async move {
        loop {
            let read = run_blocking(move || {
                let mut part = Vec::new();

                (&mut reader).take(PART_BYTES).read_to_end(&mut part)?;

                Ok::<_, io::Error>((reader, Bytes::from(part)))
            });
            let (rest, part) = match read.await.map_err(io::Error::other).flatten() {
                Ok(read) => read,
                Err(error) => {
                    log(&format!("cannot read the file of an artifact: {error}"));
                    // The client sees that the file is not complete.
                    sender.abort(error);
                    return;
                }
            };

            // An error means that the client is gone.
            if part.is_empty() || sender.send_data(part).await.is_err() {
                return;
            }

            reader = rest;
        }
    });

    Body::new(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_never_gives_a_path_and_never_breaks_the_header() {
        for (name, expected) in [
            ("report.html", "report.html"),
            ("../../etc/passwd", "passwd"),
            (r"C:\windows\a b.txt", "a%20b.txt"),
            ("a\"; filename=b", "a%22%3B%20filename%3Db"),
            ("größe\u{202e}", "gr%C3%B6%C3%9Fe%E2%80%AE"),
            ("..", "file"),
            ("a/..", "file"),
            ("a/", "file"),
        ] {
            assert_eq!(
                disposition(&FileName::new(name).unwrap()),
                format!("attachment; filename*=UTF-8''{expected}")
            );
        }
    }

    #[test]
    fn a_type_that_a_header_cannot_carry_is_not_sent() {
        for (media_type, expected) in [
            ("text/html; charset=utf-8", "text/html; charset=utf-8"),
            ("größe", "application/octet-stream"),
        ] {
            assert_eq!(content_type(&MediaType::new(media_type).unwrap()), expected);
        }
    }
}
