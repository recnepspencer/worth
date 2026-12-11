//! RFC 6455 server framing. Client frames are masked, server frames are
//! never masked. No extensions are negotiated.
use crate::{
    framing::{get, token},
    Error, MAX_FRAME_BYTES,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use bytes::Bytes;
use http::HeaderMap;
use sha1::{Digest, Sha1};

pub(crate) fn upgrade(headers: &HeaderMap) -> Result<Bytes, Error> {
    let key = get(headers, "sec-websocket-key")?.ok_or(Error::Invalid)?;
    if !token(headers, "connection", "upgrade")
        || !token(headers, "upgrade", "websocket")
        || get(headers, "sec-websocket-version")? != Some("13")
        || STANDARD.decode(key).map_err(|_| Error::Invalid)?.len() != 16
    {
        return Err(Error::Invalid);
    }
    let mut sha = Sha1::new();
    sha.update(key);
    sha.update(b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
    let accept = STANDARD.encode(sha.finalize());
    Ok(Bytes::from(format!("HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Accept: {accept}\r\n\r\n")))
}

pub(crate) fn close(code: u16) -> Bytes {
    crate::wire::frame(8, &code.to_be_bytes())
}

#[derive(Default)]
pub(crate) struct Decoder {
    partial: Vec<u8>,
    fragmented: Option<(u8, Vec<u8>)>,
}

impl Decoder {
    pub fn read(&mut self, input: &mut &[u8]) -> Result<Option<(u8, Vec<u8>)>, Error> {
        while !input.is_empty() {
            if !fill(&mut self.partial, input, 2) {
                break;
            }
            let [first, second, ..] = *self.partial else {
                return Err(Error::Invalid);
            };
            let op = first & 0x0f;
            let last = first & 0x80 != 0;
            let short = second & 0x7f;
            if first & 0x70 != 0
                || second & 0x80 == 0
                || !matches!(op,0..=2|8..=10)
                || op >= 8 && (!last || short > 125)
            {
                return Err(Error::Invalid);
            }
            let extra = match short {
                126 => 2,
                127 => 8,
                _ => 0,
            };
            if !fill(&mut self.partial, input, 6 + extra) {
                break;
            }
            let (len, mask) = length(&self.partial, short, extra)?;
            let total = len + 6 + extra;
            if !fill(&mut self.partial, input, total) {
                break;
            }
            let mut data = std::mem::take(&mut self.partial);
            data.drain(..6 + extra);
            for (b, key) in data.iter_mut().zip(mask.into_iter().cycle()) {
                *b ^= key;
            }
            if op >= 8 {
                if op == 8 {
                    valid_close(&data)?;
                }
                return Ok(Some((op, data)));
            }
            if op == 0 {
                let (_, buffer) = self.fragmented.as_mut().ok_or(Error::Invalid)?;
                if buffer.len() + data.len() > MAX_FRAME_BYTES {
                    return Err(Error::TooLarge);
                }
                buffer.extend(data);
                if last {
                    return Ok(self.fragmented.take());
                }
            } else if self.fragmented.is_some() {
                return Err(Error::Invalid);
            } else if last {
                return Ok(Some((op, data)));
            } else {
                self.fragmented = Some((op, data));
            }
        }
        Ok(None)
    }

    pub fn partial(&self) -> bool {
        !self.partial.is_empty() || self.fragmented.is_some()
    }
}

fn fill(buf: &mut Vec<u8>, input: &mut &[u8], n: usize) -> bool {
    let (part, rest) = input.split_at(n.saturating_sub(buf.len()).min(input.len()));
    buf.extend_from_slice(part);
    *input = rest;
    buf.len() >= n
}

fn length(header: &[u8], short: u8, extra: usize) -> Result<(usize, [u8; 4]), Error> {
    let [_, _, rest @ ..] = header else {
        return Err(Error::Invalid);
    };
    let (len, mask) = rest.split_at(extra);
    let mut n = if extra == 0 { usize::from(short) } else { 0 };
    for &b in len {
        n = n * 256 + usize::from(b);
        if n > MAX_FRAME_BYTES {
            return Err(Error::TooLarge);
        }
    }
    if extra == 2 && n < 126 || extra == 8 && n <= 65535 {
        return Err(Error::Invalid);
    }
    Ok((
        n,
        mask.get(..4)
            .ok_or(Error::Invalid)?
            .try_into()
            .map_err(|_| Error::Invalid)?,
    ))
}

fn valid_close(data: &[u8]) -> Result<(), Error> {
    if data.is_empty() {
        return Ok(());
    }
    let [a, b, reason @ ..] = data else {
        return Err(Error::Invalid);
    };
    let code = u16::from_be_bytes([*a, *b]);
    if !matches!(code,1000..=1003|1007..=1014|3000..=4999) || std::str::from_utf8(reason).is_err() {
        return Err(Error::Invalid);
    }
    Ok(())
}
