//! A two-byte big-endian length includes the WorthBin version and tag.
//! The prefix and payload fit in one TLS application record.
use crate::{Error, ProjectionValue};
use std::io::{self, Write};
use worth_http::RecordLayer;
pub type WorthFrame = worth_http::BinaryFrame<ProjectionValue>;
pub type WorthBin = worth_http::BinaryCodec<ProjectionValue, { MAX_FRAME_BYTES - 2 }>;
pub const MAX_FRAME_BYTES: usize = 16 * 1024;
pub const LIVE: u32 = 1;
pub(crate) fn encode(frame: &WorthFrame) -> Result<Vec<u8>, Error> {
    let data = WorthBin::encode(frame)?;
    let len = u16::try_from(data.len()).map_err(|_| Error::TooLarge)?;
    Ok([len.to_be_bytes().as_slice(), &data].concat())
}

#[derive(Default)]
pub(crate) struct Decoder(Vec<u8>);
impl Decoder {
    pub fn feed(&mut self, input: &[u8]) -> Result<Vec<WorthFrame>, Error> {
        if input.len() > MAX_FRAME_BYTES * 2 {
            return Err(Error::TooLarge);
        }
        self.0.extend_from_slice(input);
        let mut frames = Vec::new();
        let mut data = self.0.as_slice();
        while let [a, b, rest @ ..] = data {
            let len = usize::from(u16::from_be_bytes([*a, *b]));
            if !(2..=MAX_FRAME_BYTES - 2).contains(&len) {
                return Err(Error::Invalid);
            }
            let Some((body, tail)) = rest.split_at_checked(len) else {
                break;
            };
            frames.push(WorthBin::decode(body)?);
            data = tail;
        }
        self.0 = data.to_vec();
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
