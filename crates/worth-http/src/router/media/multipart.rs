//! One named file per typed field. Keep only the part head or a possible
//! delimiter. The body of a false delimiter belongs to the file.
use crate::{Error, HttpLimits};
use worth_query_host::BlobUpload;

enum State {
    Opening,
    Headers,
    File,
    Closed,
}

pub(super) struct Multipart {
    marker: Vec<u8>,
    pending: Vec<u8>,
    state: State,
    field: &'static str,
    open: Box<dyn Fn() -> Result<BlobUpload, Error> + Send>,
    limits: HttpLimits,
}

impl Multipart {
    pub fn new(
        media: &str,
        field: &'static str,
        limits: HttpLimits,
        open: impl Fn() -> Result<BlobUpload, Error> + Send + 'static,
    ) -> Result<Self, Error> {
        let (kind, params) = media.split_once(';').ok_or(Error::Invalid)?;
        if !kind.trim().eq_ignore_ascii_case("multipart/form-data") {
            return Err(Error::Invalid);
        }
        let (name, boundary, rest) = parameter(params)?;
        if !name.eq_ignore_ascii_case("boundary")
            || rest.is_some()
            || !(1..=70).contains(&boundary.len())
            || boundary.ends_with(' ')
            || !boundary
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"'()+_,-./:=? ".contains(&b))
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            marker: format!("\r\n--{boundary}").into_bytes(),
            pending: Vec::new(),
            state: State::Opening,
            field,
            open: Box::new(open),
            limits,
        })
    }

    pub fn push(&mut self, mut bytes: &[u8], writer: &mut Option<BlobUpload>) -> Result<(), Error> {
        while let Some((&b, rest)) = bytes.split_first() {
            match self.state {
                State::Opening => {
                    let opening = self.marker.get(2..).ok_or(Error::Invalid)?;
                    let n = self.pending.len();
                    let expected = opening
                        .get(n)
                        .or_else(|| b"\r\n".get(n.checked_sub(opening.len())?));
                    if expected != Some(&b) {
                        return Err(Error::Invalid);
                    }
                    self.pending.push(b);
                    if self.pending.len() == self.marker.len() {
                        self.pending.clear();
                        self.state = State::Headers;
                    }
                }
                State::Headers => {
                    if self.pending.len() >= self.limits.max_header_bytes {
                        return Err(Error::Headers);
                    }
                    if b == b'\n' && self.pending.last() != Some(&b'\r') {
                        return Err(Error::Invalid);
                    }
                    self.pending.push(b);
                    if self.pending.ends_with(b"\r\n\r\n") {
                        headers(&self.pending, self.limits.max_headers, self.field)?;
                        self.pending.clear();
                        // Only a valid, admitted part may allocate store buffers.
                        *writer = Some((self.open)()?);
                        self.state = State::File;
                    }
                }
                State::File if self.pending.is_empty() && b != b'\r' => {
                    let n = bytes
                        .iter()
                        .position(|&c| c == b'\r')
                        .unwrap_or(bytes.len());
                    let (data, remaining) = bytes.split_at(n);
                    writer
                        .as_mut()
                        .ok_or(Error::Invalid)?
                        .push(data)
                        .map_err(|_| Error::Transport)?;
                    bytes = remaining;
                    continue;
                }
                State::File => self.candidate(b, writer.as_mut().ok_or(Error::Invalid)?)?,
                State::Closed => {
                    if b"\r\n".get(self.pending.len()) != Some(&b) {
                        return Err(Error::Invalid);
                    }
                    self.pending.push(b);
                }
            }
            bytes = rest;
        }
        Ok(())
    }

    fn candidate(&mut self, b: u8, writer: &mut BlobUpload) -> Result<(), Error> {
        self.pending.push(b);
        if self.marker.starts_with(&self.pending) {
            return Ok(());
        }
        match self.pending.strip_prefix(self.marker.as_slice()) {
            Some(b"-" | b"\r") => return Ok(()),
            Some(b"--") => {
                self.pending.clear();
                self.state = State::Closed;
                return Ok(());
            }
            // A second part would exceed the single-field mount's quota.
            Some(b"\r\n") => return Err(Error::TooLarge),
            _ => {}
        }
        // CR occurs only at the beginning of the delimiter. Preserve a
        // trailing CR even when it disproved the previous candidate.
        let n = self.pending.len() - usize::from(b == b'\r');
        writer
            .push(self.pending.get(..n).ok_or(Error::Invalid)?)
            .map_err(|_| Error::Transport)?;
        self.pending.drain(..n);
        Ok(())
    }

    pub fn finish(&self) -> Result<(), Error> {
        if matches!(self.state, State::Closed) && matches!(self.pending.as_slice(), b"" | b"\r\n") {
            Ok(())
        } else {
            Err(Error::Invalid)
        }
    }
}

fn headers(bytes: &[u8], max: usize, field: &str) -> Result<(), Error> {
    let mut slots = [httparse::EMPTY_HEADER; 128];
    let slots = slots.get_mut(..max).ok_or(Error::Configuration)?;
    let httparse::Status::Complete((used, headers)) = httparse::parse_headers(bytes, slots)
        .map_err(|e| {
            if e == httparse::Error::TooManyHeaders {
                Error::Headers
            } else {
                Error::Invalid
            }
        })?
    else {
        return Err(Error::Invalid);
    };
    let mut found = false;
    let mut typed = false;
    for h in headers {
        if !found && h.name.eq_ignore_ascii_case("content-disposition") {
            disposition(
                std::str::from_utf8(h.value).map_err(|_| Error::Invalid)?,
                field,
            )?;
            found = true;
        } else if !typed && h.name.eq_ignore_ascii_case("content-type") && !h.value.is_empty() {
            typed = true;
        } else {
            return Err(Error::Invalid);
        }
    }
    if !found || used != bytes.len() {
        return Err(Error::Invalid);
    }
    Ok(())
}

fn disposition(value: &str, field: &str) -> Result<(), Error> {
    let (kind, params) = value.split_once(';').ok_or(Error::Invalid)?;
    if !kind.trim().eq_ignore_ascii_case("form-data") {
        return Err(Error::Invalid);
    }
    let mut remaining = Some(params);
    let (mut named, mut filename) = (false, false);
    while let Some(params) = remaining {
        let (key, value, rest) = parameter(params)?;
        if !named && key.eq_ignore_ascii_case("name") && value == field {
            named = true;
        } else if !filename && key.eq_ignore_ascii_case("filename") {
            filename = true; // Never interpreted as a path or authority.
        } else {
            return Err(Error::Invalid);
        }
        remaining = rest;
    }
    named.then_some(()).ok_or(Error::Invalid)
}

fn parameter(input: &str) -> Result<(&str, &str, Option<&str>), Error> {
    let (key, value) = input.split_once('=').ok_or(Error::Invalid)?;
    let (value, tail) = if let Some(quoted) = value.trim_start().strip_prefix('"') {
        let mut escaped = false;
        let end = quoted
            .find(|ch| {
                let close = !escaped && ch == '"';
                escaped = !escaped && ch == '\\';
                close
            })
            .ok_or(Error::Invalid)?;
        let (v, rest) = quoted.split_at(end);
        (
            v,
            rest.strip_prefix('"').ok_or(Error::Invalid)?.trim_start(),
        )
    } else {
        let (v, rest) = value.split_at(value.find(';').unwrap_or(value.len()));
        let v = v.trim();
        if v.is_empty()
            || !v
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&c))
        {
            return Err(Error::Invalid);
        }
        (v, rest)
    };
    let remaining = if tail.is_empty() {
        None
    } else {
        Some(tail.strip_prefix(';').ok_or(Error::Invalid)?)
    };
    Ok((key.trim(), value, remaining))
}
