//! A two-byte big-endian length includes the WorthBin version and tag.
//! The prefix and payload fit in one TLS application record.
pub(crate) mod report;
use crate::{Error, ProjectionValue};
use std::io::{self, Write};
use worth_http::RecordLayer;
use zeroize::Zeroize;
pub type WorthFrame = worth_http::BinaryFrame<ProjectionValue>;
pub type WorthBin = worth_http::BinaryCodec<ProjectionValue, { MAX_FRAME_BYTES - 2 }>;
pub const MAX_FRAME_BYTES: usize = 16 * 1024;
pub const LIVE: u32 = 1;
pub(crate) fn encode(frame: &WorthFrame) -> Result<Vec<u8>, Error> {
    let data = WorthBin::encode(frame)?;
    let len = u16::try_from(data.len()).map_err(|_| Error::TooLarge)?;
    Ok([len.to_be_bytes().as_slice(), &data].concat())
}

/// Bytes in motion, costing a parked connection one pointer.
pub(crate) type Transit = Option<Box<Vec<u8>>>;

/// A partial plaintext frame, zeroed whenever it is cleared or dropped.
#[derive(Default)]
pub(crate) struct Decoder(Transit);
impl Drop for Decoder {
    fn drop(&mut self) {
        if let Some(held) = &mut self.0 {
            held.zeroize();
        }
    }
}
impl Decoder {
    pub fn feed<F>(
        &mut self,
        input: &[u8],
        decode: fn(&[u8]) -> Result<F, Error>,
    ) -> Result<Vec<F>, Error> {
        let mut frames = Vec::new();
        let mut rest = input;
        let held = self.0.get_or_insert_default();
        while !rest.is_empty() {
            if held.len() < 2 {
                let (prefix, tail) = rest.split_at(rest.len().min(2 - held.len()));
                held.extend_from_slice(prefix);
                rest = tail;
            }
            let Some((prefix, _)) = held.split_first_chunk::<2>() else {
                break;
            };
            let len = usize::from(u16::from_be_bytes(*prefix));
            if !(2..=MAX_FRAME_BYTES - 2).contains(&len) {
                return Err(Error::Invalid);
            }
            let size = len + 2;
            let (part, tail) = rest.split_at(rest.len().min(size - held.len()));
            held.extend_from_slice(part);
            rest = tail;
            if held.len() == size {
                frames.push(decode(held.get(2..).ok_or(Error::Invalid)?)?);
                held.zeroize();
            }
        }
        if held.is_empty() {
            self.0 = None;
        }
        Ok(frames)
    }
}

pub(crate) fn flush<S>(tls: &mut RecordLayer<S>, out: &mut dyn Write) -> Result<bool, Error> {
    while !tls.pending().is_empty() {
        let Some(n) = write(out, tls.pending())? else {
            return Ok(false);
        };
        tls.advance(n)?;
    }
    Ok(true)
}
pub(crate) fn write(out: &mut dyn Write, bytes: &[u8]) -> Result<Option<usize>, Error> {
    loop {
        match out.write(bytes) {
            Ok(0) => return Err(Error::Transport),
            Ok(n) if n <= bytes.len() => return Ok(Some(n)),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            _ => return Err(Error::Transport),
        }
    }
}
