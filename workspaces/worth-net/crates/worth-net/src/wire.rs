use std::io::{self, Write};

use bytes::{BufMut, Bytes, BytesMut};
use serde::{de::DeserializeOwned, Serialize};

pub(crate) const CONTENT_TYPE: &str = "application/vnd.worth.rpc.v1";
pub(crate) const LENGTH_BYTES: usize = 4;
pub(crate) const MAX_PAYLOAD_BYTES: usize = 1024 * 1024 - LENGTH_BYTES;

#[derive(Debug)]
pub(crate) struct FrameEncodingDenied;

pub(crate) fn encode_frame(payload: &[u8]) -> Result<Bytes, FrameEncodingDenied> {
    if payload.len() > MAX_PAYLOAD_BYTES {
        return Err(FrameEncodingDenied);
    }
    let mut frame = BytesMut::with_capacity(LENGTH_BYTES + payload.len());
    frame.put_u32(payload.len() as u32);
    frame.extend_from_slice(payload);
    Ok(frame.freeze())
}

pub(crate) fn decode_framed_json<R: DeserializeOwned>(
    bytes: &[u8],
) -> Result<R, FrameEncodingDenied> {
    let (len, payload) = bytes
        .split_at_checked(LENGTH_BYTES)
        .ok_or(FrameEncodingDenied)?;
    let len = u32::from_be_bytes(len.try_into().expect("fixed frame prefix")) as usize;
    if len != payload.len() || len > MAX_PAYLOAD_BYTES {
        return Err(FrameEncodingDenied);
    }
    serde_json::from_slice(payload).map_err(|_| FrameEncodingDenied)
}

pub(crate) fn bounded_json(
    value: &impl Serialize,
    limit: usize,
) -> Result<Vec<u8>, FrameEncodingDenied> {
    let mut writer = BoundedJson {
        bytes: Vec::new(),
        limit,
    };
    serde_json::to_writer(&mut writer, value).map_err(|_| FrameEncodingDenied)?;
    Ok(writer.bytes)
}

struct BoundedJson {
    bytes: Vec<u8>,
    limit: usize,
}

impl Write for BoundedJson {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.limit - self.bytes.len() {
            return Err(io::Error::other("framed JSON exceeds capacity"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
