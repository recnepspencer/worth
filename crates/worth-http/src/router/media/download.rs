use super::{Data, Reply};
use crate::{framing::get, Error};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as BASE, Engine as _};
use http::{HeaderMap, StatusCode};
use std::io::{Read, Seek, SeekFrom};
use worth_id::Domain;
use worth_query_decl::lowering::Derivation;
use worth_query_host::BlobReader;

/// Called only after the session has disclosed the field and pinned its
/// object. Validators and lengths come from that very same reader.
pub(super) fn download(mut reader: BlobReader, headers: &HeaderMap) -> Result<Reply, Error> {
    let digest = Derivation::new(Domain::HttpRepresentation)
        .framed(b"blob")
        .fixed(&reader.content_digest())
        .finish();
    let etag = format!("\"{}\"", BASE.encode(digest));
    let mut fields = format!("ETag: {etag}\r\nAccept-Ranges: bytes\r\n");
    if let Some(tags) = get(headers, "if-match")?
        && tags != "*"
        && !tags.split(',').any(|t| t.trim() == etag)
    {
        return Err(Error::Precondition);
    }
    if let Some(tags) = get(headers, "if-none-match")?
        && (tags == "*"
            || tags
                .split(',')
                .map(str::trim)
                .any(|t| t.strip_prefix("W/").unwrap_or(t) == etag))
    {
        return Ok(Reply::empty(StatusCode::NOT_MODIFIED, fields));
    }
    let len = reader.len();
    let (status, count) = if let Some(range) = get(headers, "range")?
        && get(headers, "if-range")?.is_none_or(|v| v == etag)
    {
        let Some((start, end)) = interval(range, len) else {
            return Ok(Reply::empty(
                StatusCode::RANGE_NOT_SATISFIABLE,
                format!("Accept-Ranges: bytes\r\nContent-Range: bytes */{len}\r\n"),
            ));
        };
        reader
            .seek(SeekFrom::Start(start))
            .map_err(|_| Error::Transport)?;
        fields.push_str(&format!("Content-Range: bytes {start}-{end}/{len}\r\n"));
        (StatusCode::PARTIAL_CONTENT, end - start + 1)
    } else {
        (StatusCode::OK, len)
    };
    Ok(Reply {
        status,
        headers: fields,
        data: Data::Blob(reader.take(count)),
    })
}

fn interval(range: &str, len: u64) -> Option<(u64, u64)> {
    let (unit, range) = range.split_once('=')?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let last = len.checked_sub(1)?;
    let (first, end) = range.trim().split_once('-')?;
    let number = |n: &str| {
        if n.is_empty() || !n.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        Some(n.parse::<u64>().unwrap_or(u64::MAX))
    };
    let (start, end) = if first.is_empty() {
        (len.saturating_sub(number(end)?), last)
    } else {
        (
            number(first)?,
            if end.is_empty() {
                last
            } else {
                number(end)?.min(last)
            },
        )
    };
    (start <= end).then_some((start, end))
}
