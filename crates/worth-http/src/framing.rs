//! Strict HTTP/1.1 message boundaries. A refused head always closes the
//! connection. Body storage is created only after the caller is admitted.
use crate::{Error, HttpLimits};
use bytes::Bytes;
use http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode};
use serde_json::Value;

pub(crate) struct Head {
    pub path: String,
    pub post: bool,
    pub close: bool,
    pub headers: HeaderMap,
    pub body: Body,
}

pub(crate) enum Body {
    Fixed(usize),
    Chunked(Chunk, usize),
}

pub(crate) enum Chunk {
    Size(Vec<u8>),
    Data(usize),
    End(u8),
    Last(u8),
}

pub(crate) fn head(
    buffer: &mut Vec<u8>,
    input: &mut &[u8],
    limits: HttpLimits,
) -> Result<Option<Head>, Error> {
    while let Some((&b, rest)) = input.split_first() {
        *input = rest;
        if buffer.len() >= limits.max_header_bytes {
            return Err(Error::Headers);
        }
        if b == b'\n' && buffer.last() != Some(&b'\r') {
            return Err(Error::Invalid);
        }
        buffer.push(b);
        if buffer.ends_with(b"\r\n\r\n") {
            return parse(&std::mem::take(buffer), limits).map(Some);
        }
    }
    Ok(None)
}

fn parse(bytes: &[u8], limits: HttpLimits) -> Result<Head, Error> {
    let mut storage = [httparse::EMPTY_HEADER; 128];
    let headers = storage
        .get_mut(..limits.max_headers)
        .ok_or(Error::Configuration)?;
    let mut req = httparse::Request::new(headers);
    let end = req.parse(bytes).map_err(|err| {
        if err == httparse::Error::TooManyHeaders {
            Error::Headers
        } else {
            Error::Invalid
        }
    })?;
    if end != httparse::Status::Complete(bytes.len())
        || req.version != Some(1)
        || bytes.starts_with(b"\r")
    {
        return Err(Error::Invalid);
    }
    let post = match req.method {
        Some("GET") => false,
        Some("POST") => true,
        _ => return Err(Error::Invalid),
    };
    let path = req
        .path
        .filter(|p| p.starts_with('/') && !p.contains('#'))
        .ok_or(Error::Invalid)?
        .to_owned();
    let mut headers = HeaderMap::new();
    for h in req.headers.iter() {
        let name = HeaderName::from_bytes(h.name.as_bytes()).map_err(|_| Error::Invalid)?;
        let value = HeaderValue::from_bytes(h.value).map_err(|_| Error::Invalid)?;
        if headers.insert(name, value).is_some() {
            return Err(Error::Invalid);
        }
    }
    let host = get(&headers, "host")?.ok_or(Error::Invalid)?;
    if host.is_empty()
        || host.contains([',', ' ', '@', '/'])
        || headers.contains_key(header::EXPECT)
    {
        return Err(Error::Invalid);
    }
    let body = match (
        get(&headers, "content-length")?,
        get(&headers, "transfer-encoding")?,
    ) {
        (Some(_), Some(_)) => return Err(Error::Invalid),
        (None, Some(te)) if te.eq_ignore_ascii_case("chunked") && post => {
            Body::Chunked(Chunk::Size(Vec::new()), 0)
        }
        (None, Some(_)) => return Err(Error::Invalid),
        (Some(len), None) => {
            if !len.bytes().all(|c| c.is_ascii_digit()) {
                return Err(Error::Invalid);
            }
            let len = len.parse().map_err(|_| Error::Invalid)?;
            if !post && len != 0 {
                return Err(Error::Invalid);
            }
            Body::Fixed(len)
        }
        (None, None) => Body::Fixed(0),
    };
    Ok(Head {
        path,
        post,
        close: token(&headers, "connection", "close"),
        headers,
        body,
    })
}

pub(crate) fn get<'a>(headers: &'a HeaderMap, name: &str) -> Result<Option<&'a str>, Error> {
    headers
        .get(name)
        .map(|v| v.to_str().map_err(|_| Error::Invalid))
        .transpose()
}

pub(crate) fn token(headers: &HeaderMap, name: &str, wanted: &str) -> bool {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(',')
                .any(|item| item.trim().eq_ignore_ascii_case(wanted))
        })
}

impl Body {
    pub fn check_limit(&self, max: usize) -> Result<(), Error> {
        if matches!(self, Self::Fixed(n) if *n > max) {
            return Err(Error::TooLarge);
        }
        Ok(())
    }

    pub fn consume(
        &mut self,
        input: &mut &[u8],
        max: usize,
        mut push: impl FnMut(&[u8]) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        match self {
            Self::Fixed(left) => take(left, input, &mut push),
            Self::Chunked(chunk, total) => chunk.consume(input, total, max, &mut push),
        }
    }
}

fn take(
    left: &mut usize,
    input: &mut &[u8],
    push: &mut impl FnMut(&[u8]) -> Result<(), Error>,
) -> Result<bool, Error> {
    let (prefix, rest) = input.split_at((*left).min(input.len()));
    *input = rest;
    *left -= prefix.len();
    if !prefix.is_empty() {
        push(prefix)?;
    }
    Ok(*left == 0)
}

impl Chunk {
    fn consume(
        &mut self,
        input: &mut &[u8],
        total: &mut usize,
        max: usize,
        push: &mut impl FnMut(&[u8]) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        while let Some((&b, rest)) = input.split_first() {
            match self {
                Self::Data(left) => {
                    if take(left, input, push)? {
                        *self = Self::End(0);
                    }
                    continue;
                }
                Self::Size(line) => {
                    *input = rest;
                    if line.len() >= 18 {
                        return Err(Error::Invalid);
                    }
                    line.push(b);
                    if let Some(hex) = line.strip_suffix(b"\r\n") {
                        if !hex.iter().all(u8::is_ascii_hexdigit) {
                            return Err(Error::Invalid);
                        }
                        let size = usize::from_str_radix(
                            std::str::from_utf8(hex).map_err(|_| Error::Invalid)?,
                            16,
                        )
                        .map_err(|_| Error::Invalid)?;
                        if size > max.saturating_sub(*total) {
                            return Err(Error::TooLarge);
                        }
                        *total += size;
                        *self = if size == 0 {
                            Self::Last(0)
                        } else {
                            Self::Data(size)
                        };
                    }
                }
                Self::End(n) | Self::Last(n) => {
                    if *n == 0 && b == b'\r' {
                        *n = 1;
                    } else if *n == 1 && b == b'\n' {
                        if matches!(self, Self::Last(_)) {
                            *input = rest;
                            return Ok(true);
                        }
                        *self = Self::Size(Vec::new());
                    } else {
                        return Err(Error::Invalid);
                    }
                }
            }
            *input = rest;
        }
        Ok(false)
    }
}

pub(crate) fn problem(e: &Error) -> Bytes {
    let (status, body) = e.problem();
    reply(status, &body, None, true)
}

pub(crate) fn reply(status: StatusCode, body: &Value, etag: Option<&str>, close: bool) -> Bytes {
    let media = if status.is_success() {
        "application/json"
    } else {
        "application/problem+json"
    };
    let tag = etag.map_or_else(String::new, |s| format!("ETag: \"{s}\"\r\n"));
    let connection = if close { "Connection: close\r\n" } else { "" };
    let body = body.to_string();
    Bytes::from(format!("HTTP/1.1 {status}\r\nContent-Type: {media}\r\nCache-Control: private, no-store\r\n{tag}{connection}Content-Length: {}\r\n\r\n{body}",body.len()))
}

pub(crate) const SSE:&[u8]=b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n";
