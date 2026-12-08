use std::{fmt::Write, io, ops::Range};

use bytes::Bytes;
use futures_util::stream::poll_fn;
use http::{header, HeaderMap, HeaderValue, Response, StatusCode};
use http_body::Frame;
use http_body_util::{BodyExt, Empty, StreamBody};
use tokio::sync::{mpsc, oneshot};
use worth_query_host::facade::blobs::AuthorizedBlobReader;

use super::selection::{select, Selection};
use crate::{protocol::ProblemDetails, server::WireResponse};

const CHUNK_BYTES: usize = 256 * 1024;

pub(super) fn serve(
    mut reader: AuthorizedBlobReader<'_>,
    headers: &HeaderMap,
    content_type: HeaderValue,
    reply: oneshot::Sender<Result<WireResponse, ProblemDetails>>,
) {
    let length = reader.reference().byte_len();
    let etag = etag(reader.reference().digest());
    let mut response = Response::builder()
        .header(header::ETAG, etag.as_str())
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "private, no-cache");
    let range = match select(headers, &etag, length) {
        Selection::NotModified => {
            send(reply, empty(response.status(StatusCode::NOT_MODIFIED)));
            return;
        }
        Selection::Unsatisfiable => {
            send(
                reply,
                empty(
                    response
                        .status(StatusCode::RANGE_NOT_SATISFIABLE)
                        .header(header::CONTENT_RANGE, format!("bytes */{length}")),
                ),
            );
            return;
        }
        Selection::Full => 0..length,
        Selection::Partial(range) => {
            response = response.status(StatusCode::PARTIAL_CONTENT).header(
                header::CONTENT_RANGE,
                format!("bytes {}-{}/{length}", range.start, range.end - 1),
            );
            range
        }
    };
    let bytes = range.end - range.start;
    response = response
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CONTENT_LENGTH, bytes);
    let (tx, rx) = mpsc::channel(2);
    let body = StreamBody::new(frames(rx, bytes)).boxed_unsync();
    if send(
        reply,
        response
            .body(body)
            .expect("validated blob response headers"),
    ) {
        pump(&mut reader, range, tx);
    }
}

fn frames(
    mut rx: mpsc::Receiver<io::Result<Bytes>>,
    mut remaining: u64,
) -> impl futures_util::Stream<Item = io::Result<Frame<Bytes>>> + Send {
    poll_fn(move |cx| {
        if remaining == 0 {
            return std::task::Poll::Ready(None);
        }
        rx.poll_recv(cx).map(|next| {
            Some(match next {
                Some(Ok(bytes)) => {
                    remaining -= bytes.len() as u64;
                    Ok(Frame::data(bytes))
                }
                error => {
                    remaining = 0;
                    Err(error.and_then(Result::err).unwrap_or_else(|| {
                        io::Error::new(io::ErrorKind::UnexpectedEof, "blob stream ended early")
                    }))
                }
            })
        })
    })
}

// The slot is reserved before reading, so a stalled receiver holds at most two
// HTTP payload windows, including any window the producer is filling.
fn pump(
    reader: &mut AuthorizedBlobReader<'_>,
    mut range: Range<u64>,
    tx: mpsc::Sender<io::Result<Bytes>>,
) {
    let runtime = tokio::runtime::Handle::current();
    while !range.is_empty() {
        let Ok(slot) = runtime.block_on(tx.reserve()) else {
            return;
        };
        let count = (range.end - range.start).min(CHUNK_BYTES as u64) as usize;
        let mut bytes = vec![0; count];
        match reader.read_range(range.start..range.start + count as u64, &mut bytes) {
            Ok(read) if read == count => {
                range.start += count as u64;
                slot.send(Ok(Bytes::from(bytes)));
            }
            _ => {
                slot.send(Err(io::Error::other("blob range read failed")));
                return;
            }
        }
    }
    // The Body ends after yielding the declared bytes. Closing it also
    // releases this wait on disconnect, including with a full channel.
    runtime.block_on(tx.closed());
}

fn etag(digest: [u8; 32]) -> String {
    let mut value = String::with_capacity(66);
    value.push('"');
    for byte in digest {
        write!(&mut value, "{byte:02x}").expect("writing a String is infallible");
    }
    value.push('"');
    value
}

fn empty(response: http::response::Builder) -> WireResponse {
    response
        .body(Empty::new().map_err(|never| match never {}).boxed_unsync())
        .expect("valid empty blob response")
}

fn send(
    reply: oneshot::Sender<Result<WireResponse, ProblemDetails>>,
    response: WireResponse,
) -> bool {
    reply.send(Ok(response)).is_ok()
}
