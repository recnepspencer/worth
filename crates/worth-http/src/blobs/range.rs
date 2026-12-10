//! Ranged blob downloads, disclosure first. The row is read as the
//! principal observes it and the field must be disclosed before the
//! reader opens: an invisible row, a withheld field, an empty field and an
//! absent row all answer the same `404`, before any `Range` is parsed or
//! any length is known. Only a disclosed blob answers `206`, `416` or
//! `200`, and its bytes stream from the reader in bounded frames.

use std::io::{Read, Seek, SeekFrom};

use bytes::Bytes;
use http::header::{ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE};
use http::{HeaderMap, HeaderValue, StatusCode};
use tokio::sync::mpsc;
use worth_query_host::{BlobReader, EntityId, Error as HostError, Session};

use crate::message::HttpResponse;
use crate::problem::{ProblemDetails, ProblemKind};

/// Opens the blob a route's field of row `entity` holds, as the session's
/// principal observes it.
pub(crate) type Opener<P> =
    dyn Fn(&Session<P>, EntityId) -> Result<Option<BlobReader>, HostError> + Send + Sync;

/// Bytes per streamed frame.
const FRAME: usize = 64 * 1024;

/// A disclosed blob ready to stream: status, headers and what to read.
pub(crate) struct Download {
    pub(crate) status: StatusCode,
    pub(crate) headers: HeaderMap,
    reader: BlobReader,
    remaining: u64,
}

/// The single byte range `header` asks of a blob of `length` bytes:
/// `Ok(None)` for the whole blob (no header, or one this server ignores,
/// as RFC 9110 allows: several ranges or another unit), `Err` when it is
/// unsatisfiable.
fn range(header: Option<&HeaderValue>, length: u64) -> Result<Option<(u64, u64)>, ProblemKind> {
    let Some(spec) = header
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("bytes="))
    else {
        return Ok(None);
    };
    if spec.contains(',') {
        return Ok(None);
    }
    let Some((first, last)) = spec.trim().split_once('-') else {
        return Ok(None);
    };
    let number = |text: &str| text.parse::<u64>().ok();
    let (start, end) = match (first.is_empty(), last.is_empty()) {
        // `bytes=-n`: the last n bytes.
        (true, false) => match number(last) {
            Some(0) => return Err(ProblemKind::RangeNotSatisfiable),
            Some(suffix) => (length.saturating_sub(suffix), length.saturating_sub(1)),
            None => return Ok(None),
        },
        (false, _) => match (
            number(first),
            last.is_empty().then_some(u64::MAX).or_else(|| number(last)),
        ) {
            (Some(start), Some(end)) if start <= end => (start, end.min(length.saturating_sub(1))),
            _ => return Ok(None),
        },
        (true, true) => return Ok(None),
    };
    match start < length && start <= end {
        true => Ok(Some((start, end))),
        false => Err(ProblemKind::RangeNotSatisfiable),
    }
}

fn header(text: String) -> Option<HeaderValue> {
    HeaderValue::from_str(&text).ok()
}

/// Opens row `entity`'s blob through `open`, disclosure first, then
/// selects the range `range_header` asks.
pub(crate) fn download<P>(
    session: &Session<P>,
    open: &Opener<P>,
    entity: EntityId,
    range_header: Option<&HeaderValue>,
) -> Result<Download, HttpResponse> {
    let refuse = |problem: ProblemDetails| HttpResponse::problem(&problem);
    let reader = match open(session, entity) {
        Ok(Some(reader)) => reader,
        Ok(None) => return Err(refuse(ProblemKind::NotFound.into())),
        Err(error) => return Err(refuse(ProblemDetails::from_host(&error))),
    };
    let length = reader.len();
    let mut headers = HeaderMap::new();
    headers.insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    let (status, start, end) = match range(range_header, length) {
        Ok(Some((start, end))) => {
            let value = header(format!("bytes {start}-{end}/{length}"))
                .ok_or_else(|| refuse(ProblemKind::Internal.into()))?;
            headers.insert(CONTENT_RANGE, value);
            (StatusCode::PARTIAL_CONTENT, start, end)
        }
        Ok(None) => (StatusCode::OK, 0, length.saturating_sub(1)),
        Err(kind) => {
            let response = refuse(kind.into());
            return Err(match header(format!("bytes */{length}")) {
                Some(value) => response.with_header(CONTENT_RANGE, value),
                None => response,
            });
        }
    };
    let remaining = match length {
        0 => 0,
        _ => end.saturating_sub(start).saturating_add(1),
    };
    headers.insert(CONTENT_LENGTH, HeaderValue::from(remaining));
    let mut reader = reader;
    reader
        .seek(SeekFrom::Start(start))
        .map_err(|_| refuse(ProblemKind::Unavailable.into()))?;
    Ok(Download {
        status,
        headers,
        reader,
        remaining,
    })
}

impl Download {
    /// Streams the selected bytes into `frames`; blocks, so run it on a
    /// blocking thread. Stops early when the receiver hangs up.
    pub(crate) fn stream(mut self, frames: &mpsc::Sender<Bytes>) {
        while self.remaining > 0 {
            let want = usize::try_from(self.remaining).unwrap_or(FRAME).min(FRAME);
            let mut buffer = vec![0u8; want];
            let read = match self.reader.read(&mut buffer) {
                Ok(0) | Err(_) => return,
                Ok(read) => read,
            };
            buffer.truncate(read);
            self.remaining = self
                .remaining
                .saturating_sub(u64::try_from(read).unwrap_or(u64::MAX));
            if frames.blocking_send(Bytes::from(buffer)).is_err() {
                return;
            }
        }
    }
}
