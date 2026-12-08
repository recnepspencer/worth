use bytes::Bytes;

use crate::protocol::ProblemDetails;

#[cfg(test)]
mod tests;

pub(super) const CHUNK_BYTES: usize = 256 * 1024;
const MAX_PADDING_BYTES: usize = 8 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Delimiter {
    Part,
    Close,
}

/// A scanner lends ordinary payload directly from the current Hyper frame.
/// Only a possible delimiter spans frames, in at most boundary.len() + 6 bytes.
pub(super) struct Scanner<Next> {
    next: Next,
    frame: Bytes,
    position: usize,
    delimiter: Vec<u8>,
    remaining: u64,
}

impl<Next: FnMut() -> Result<Option<Bytes>, ProblemDetails>> Scanner<Next> {
    pub(super) fn new(next: Next, boundary: &[u8], max_wire_bytes: u64) -> Self {
        let mut delimiter = Vec::with_capacity(boundary.len() + 4);
        delimiter.extend_from_slice(b"\r\n--");
        delimiter.extend_from_slice(boundary);
        Self {
            next,
            frame: Bytes::new(),
            position: 0,
            delimiter,
            remaining: max_wire_bytes,
        }
    }

    pub(super) fn first(&mut self) -> Result<Delimiter, ProblemDetails> {
        // Start at a virtual CRLF so both a first delimiter and an optional
        // MIME preamble use the same matching rules.
        self.frame = Bytes::from_static(b"\r\n");
        self.part(|_| Ok(()))
    }

    pub(super) fn header_line(
        &mut self,
        line: &mut Vec<u8>,
        limit: usize,
    ) -> Result<(), ProblemDetails> {
        line.clear();
        while line.len() < limit {
            line.push(self.byte()?.ok_or_else(ProblemDetails::bad_request)?);
            if line.ends_with(b"\n") {
                if !line.ends_with(b"\r\n") {
                    return Err(ProblemDetails::bad_request());
                }
                return Ok(());
            }
        }
        Err(ProblemDetails::too_large())
    }

    pub(super) fn part(
        &mut self,
        mut write: impl FnMut(&[u8]) -> Result<(), ProblemDetails>,
    ) -> Result<Delimiter, ProblemDetails> {
        let mut tail = [0; 76];
        let mut used = 0;
        loop {
            if !self.refill()? {
                return Err(ProblemDetails::bad_request());
            }
            if used == 0 {
                let window = &self.frame[self.position..];
                let size = window.len().min(CHUNK_BYTES);
                let ordinary = window[..size]
                    .iter()
                    .position(|byte| *byte == b'\r')
                    .unwrap_or(size);
                if ordinary != 0 {
                    write(&window[..ordinary])?;
                    self.position += ordinary;
                    continue;
                }
            }
            let byte = self.frame[self.position];
            self.position += 1;
            tail[used] = byte;
            used += 1;
            match self.candidate(&tail[..used]) {
                Candidate::Prefix => {}
                Candidate::Part => return Ok(Delimiter::Part),
                Candidate::Line(delimiter) => {
                    match self.finish_line(delimiter, &tail[..used], &mut write)? {
                        Line::End => return Ok(delimiter),
                        Line::Payload => used = 0,
                        Line::StartsWithCr => used = 1,
                    }
                }
                Candidate::Payload => {
                    // The only possible new start in a rejected candidate
                    // is a later CR, since boundary syntax excludes CR/LF.
                    let retained = tail[1..used]
                        .iter()
                        .rposition(|&byte| byte == b'\r')
                        .map_or(used, |index| index + 1);
                    write(&tail[..retained])?;
                    tail.copy_within(retained..used, 0);
                    used -= retained;
                }
            }
        }
    }

    fn finish_line(
        &mut self,
        delimiter: Delimiter,
        tail: &[u8],
        write: &mut impl FnMut(&[u8]) -> Result<(), ProblemDetails>,
    ) -> Result<Line, ProblemDetails> {
        let mut padding = Vec::new();
        let after = loop {
            match self.byte()? {
                Some(byte @ (b' ' | b'\t')) => {
                    if padding.len() == MAX_PADDING_BYTES {
                        return Err(ProblemDetails::too_large());
                    }
                    padding.push(byte);
                }
                after => break after,
            }
        };
        let next = match after {
            None if delimiter == Delimiter::Close => return Ok(Line::End),
            Some(b'\r') => match self.byte()? {
                Some(b'\n') => return Ok(Line::End),
                Some(next) => next,
                None => return Err(ProblemDetails::bad_request()),
            },
            Some(next) => next,
            None => return Err(ProblemDetails::bad_request()),
        };
        write(tail)?;
        write(&padding)?;
        if after == Some(b'\r') {
            write(b"\r")?;
        }
        if next == b'\r' {
            Ok(Line::StartsWithCr)
        } else {
            write(&[next])?;
            Ok(Line::Payload)
        }
    }

    pub(super) fn end(mut self) -> Result<(), ProblemDetails> {
        // Consume the optional epilogue and validate HTTP body framing.
        loop {
            self.position = self.frame.len();
            if !self.refill()? {
                return Ok(());
            }
        }
    }

    fn candidate(&self, tail: &[u8]) -> Candidate {
        if self.delimiter.starts_with(tail) {
            return Candidate::Prefix;
        }
        match tail.strip_prefix(self.delimiter.as_slice()) {
            Some(b"\r" | b"-") => Candidate::Prefix,
            Some(b"\r\n") => Candidate::Part,
            Some(b" " | b"\t") => Candidate::Line(Delimiter::Part),
            Some(b"--") => Candidate::Line(Delimiter::Close),
            _ => Candidate::Payload,
        }
    }

    fn byte(&mut self) -> Result<Option<u8>, ProblemDetails> {
        if !self.refill()? {
            return Ok(None);
        }
        let byte = self.frame[self.position];
        self.position += 1;
        Ok(Some(byte))
    }

    fn refill(&mut self) -> Result<bool, ProblemDetails> {
        while self.position == self.frame.len() {
            self.frame = Bytes::new();
            self.position = 0;
            let Some(frame) = (self.next)()? else {
                return Ok(false);
            };
            self.remaining = self
                .remaining
                .checked_sub(frame.len() as u64)
                .ok_or_else(ProblemDetails::too_large)?;
            self.frame = frame;
        }
        Ok(true)
    }
}

enum Candidate {
    Prefix,
    Part,
    Line(Delimiter),
    Payload,
}

enum Line {
    End,
    Payload,
    StartsWithCr,
}
