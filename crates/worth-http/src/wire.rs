//! WorthBin v1 is a version byte, a stable type byte, then one compact
//! MessagePack value. Maps are sorted by key. No debug representations,
//! internal receipts or global positions enter a page or its cursor.
use crate::Error;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as BASE, Engine as _};
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use worth_query_host::{Derivation, Domain, EntityId};

pub const MAX_FRAME_BYTES: usize = 1024 * 1024;

/// The disclosed page cursor from Reset, Delta or a strong HTTP ETag.
/// Its equality is tested again inside every transaction attempt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ExpectedHead(String);
impl ExpectedHead {
    pub fn new(cursor: String) -> Self {
        Self(cursor)
    }
    pub(crate) fn into_cursor(self) -> String {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum WorthFrame {
    Subscribe {
        path: String,
        params: Value,
    },
    Unsubscribe,
    Resume {
        path: String,
        params: Value,
        cursor: String,
    },
    Reset {
        page: Value,
        cursor: String,
    },
    Delta {
        changes: Vec<Value>,
        cursor: String,
    },
    Action {
        path: String,
        input: Value,
        key: String,
        expected: Option<ExpectedHead>,
    },
    BlobChunk(Bytes),
    UpToDate {
        cursor: String,
    },
    Revoked,
    KeepAlive,
    Answer(Value),
}

pub struct WorthBin;

impl WorthBin {
    pub fn encode(frame: &WorthFrame) -> Result<Bytes, Error> {
        use WorthFrame::*;
        let mut out = vec![1];
        match frame {
            Subscribe { path, params } => payload(&mut out, 1, (path, params))?,
            Unsubscribe => out.push(2),
            Resume {
                path,
                params,
                cursor,
            } => payload(&mut out, 3, (path, params, cursor))?,
            Reset { page, cursor } => payload(&mut out, 4, (page, cursor))?,
            Delta { changes, cursor } => payload(&mut out, 5, (changes, cursor))?,
            Action {
                path,
                input,
                key,
                expected,
            } => payload(&mut out, 6, (path, input, key, expected))?,
            BlobChunk(chunk) => {
                out.push(7);
                out.extend_from_slice(chunk);
            }
            UpToDate { cursor } => payload(&mut out, 8, cursor)?,
            Revoked => out.push(9),
            KeepAlive => out.push(10),
            Answer(value) => payload(&mut out, 11, value)?,
        }
        bounded(out)
    }

    pub fn decode(bytes: &[u8]) -> Result<WorthFrame, Error> {
        use WorthFrame::*;
        if bytes.len() > MAX_FRAME_BYTES {
            return Err(Error::TooLarge);
        }
        let [1, tag, data @ ..] = bytes else {
            return Err(Error::Invalid);
        };
        let frame = match tag {
            1 => {
                let (path, params) = read(data)?;
                Subscribe { path, params }
            }
            2 => Unsubscribe,
            3 => {
                let (path, params, cursor) = read(data)?;
                Resume {
                    path,
                    params,
                    cursor,
                }
            }
            4 => {
                let (page, cursor) = read(data)?;
                Reset { page, cursor }
            }
            5 => {
                let (changes, cursor) = read(data)?;
                Delta { changes, cursor }
            }
            6 => {
                let (path, input, key, expected) = read(data)?;
                Action {
                    path,
                    input,
                    key,
                    expected,
                }
            }
            7 => BlobChunk(Bytes::copy_from_slice(data)),
            8 => UpToDate {
                cursor: read(data)?,
            },
            9 => Revoked,
            10 => KeepAlive,
            11 => Answer(read(data)?),
            _ => return Err(Error::Invalid),
        };
        // Reject trailing data, duplicate keys and non-canonical encodings.
        if Self::encode(&frame)? != bytes {
            return Err(Error::Invalid);
        }
        Ok(frame)
    }
}

fn read<T: serde::de::DeserializeOwned>(data: &[u8]) -> Result<T, Error> {
    let mut decoder = rmp_serde::Deserializer::from_read_ref(data);
    decoder.set_max_depth(64);
    T::deserialize(&mut decoder).map_err(|_| Error::Invalid)
}

fn payload(out: &mut Vec<u8>, tag: u8, value: impl Serialize) -> Result<(), Error> {
    out.push(tag);
    rmp_serde::encode::write(out, &value).map_err(|_| Error::Encoding)
}

pub(crate) fn bounded(out: Vec<u8>) -> Result<Bytes, Error> {
    if out.len() > MAX_FRAME_BYTES {
        Err(Error::TooLarge)
    } else {
        Ok(out.into())
    }
}

pub(crate) fn canonical(value: &Value) -> Result<Vec<u8>, Error> {
    rmp_serde::to_vec(value).map_err(|_| Error::Encoding)
}

pub(crate) fn cursor(page: &Value) -> Result<String, Error> {
    Ok(BASE.encode(
        Derivation::new(Domain::HttpRepresentation)
            .framed(&canonical(page)?)
            .finish(),
    ))
}

pub(crate) fn id(entity: EntityId) -> String {
    BASE.encode(entity.to_le_bytes())
}

pub(crate) fn frame(op: u8, data: &[u8]) -> Bytes {
    let mut bytes = Vec::with_capacity(data.len() + 10);
    bytes.push(0x80 | op);
    match data.len() {
        0..=125 => bytes.push(u8::try_from(data.len()).unwrap_or(125)),
        126..=65535 => {
            bytes.push(126);
            bytes.extend_from_slice(&u16::try_from(data.len()).unwrap_or(u16::MAX).to_be_bytes());
        }
        _ => {
            bytes.push(127);
            bytes.extend_from_slice(&u64::try_from(data.len()).unwrap_or(u64::MAX).to_be_bytes());
        }
    }
    bytes.extend_from_slice(data);
    bytes.into()
}

#[derive(Clone)]
pub(crate) struct Encoded {
    pub binary: Bytes,
    pub text: Bytes,
    pub sse: Bytes,
}

impl Encoded {
    pub fn new(frame: &WorthFrame) -> Result<Self, Error> {
        let binary = WorthBin::encode(frame)?;
        let text = bounded(serde_json::to_vec(frame).map_err(|_| Error::Encoding)?)?;
        let sse = Bytes::from([b"data: ".as_slice(), &text, b"\n\n"].concat());
        Ok(Self {
            binary: self::frame(2, &binary),
            text: self::frame(1, &text),
            sse,
        })
    }
}
