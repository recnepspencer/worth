//! WorthBin v1 is a version byte, a stable type byte, then one compact
//! MessagePack value. Maps are sorted by key. No debug representations,
//! internal receipts or global positions enter a page or its cursor.
use crate::Error;
use bytes::Bytes;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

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
    #[cfg(feature = "http")]
    pub(crate) fn into_cursor(self) -> String {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum BinaryFrame<Value> {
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
    Credit {
        stream: u32,
        frames: u16,
    },
    Ack {
        stream: u32,
        sequence: u64,
    },
    Withdraw,
    PageTooLarge,
}

pub struct BinaryCodec<Value, const LIMIT: usize = MAX_FRAME_BYTES>(
    std::marker::PhantomData<Value>,
);

impl<Value: Serialize + DeserializeOwned, const LIMIT: usize> BinaryCodec<Value, LIMIT> {
    pub fn encode(frame: &BinaryFrame<Value>) -> Result<Bytes, Error> {
        let limit = LIMIT.min(MAX_FRAME_BYTES);
        if limit < 2 {
            return Err(Error::TooLarge);
        }
        let mut out = Bounded {
            bytes: vec![1],
            limit,
            overflow: false,
        };
        frame.write_payload(&mut out)?;
        Ok(out.bytes.into())
    }
    pub fn decode(bytes: &[u8]) -> Result<BinaryFrame<Value>, Error> {
        if bytes.len() > LIMIT.min(MAX_FRAME_BYTES) {
            return Err(Error::TooLarge);
        }
        let [1, tag, data @ ..] = bytes else {
            return Err(Error::Invalid);
        };
        let frame = BinaryFrame::read_payload(*tag, data)?;
        // Reject trailing data, duplicate keys and non-canonical encodings.
        if Self::encode(&frame)? != bytes {
            return Err(Error::Invalid);
        }
        Ok(frame)
    }
}

impl<Value: Serialize + DeserializeOwned> BinaryFrame<Value> {
    fn write_payload(&self, out: &mut Bounded) -> Result<(), Error> {
        use BinaryFrame::*;
        match self {
            Subscribe { path, params } => payload(out, 1, (path, params))?,
            Unsubscribe => out.bytes.push(2),
            Resume {
                path,
                params,
                cursor,
            } => payload(out, 3, (path, params, cursor))?,
            Reset { page, cursor } => payload(out, 4, (page, cursor))?,
            Delta { changes, cursor } => payload(out, 5, (changes, cursor))?,
            Action {
                path,
                input,
                key,
                expected,
            } => payload(out, 6, (path, input, key, expected))?,
            BlobChunk(chunk) => {
                out.bytes.push(7);
                out.append(chunk)?;
            }
            UpToDate { cursor } => payload(out, 8, cursor)?,
            Revoked => out.bytes.push(9),
            KeepAlive => out.bytes.push(10),
            Answer(value) => payload(out, 11, value)?,
            Credit { stream, frames } => payload(out, 12, (stream, frames))?,
            Ack { stream, sequence } => payload(out, 13, (stream, sequence))?,
            Withdraw => out.bytes.push(14),
            PageTooLarge => out.bytes.push(15),
        }
        Ok(())
    }
    fn read_payload(tag: u8, data: &[u8]) -> Result<Self, Error> {
        use BinaryFrame::*;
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
            12 => {
                let (stream, frames) = read(data)?;
                Credit { stream, frames }
            }
            13 => {
                let (stream, sequence) = read(data)?;
                Ack { stream, sequence }
            }
            14 => Withdraw,
            15 => PageTooLarge,
            _ => return Err(Error::Invalid),
        };
        Ok(frame)
    }
}

fn read<T: serde::de::DeserializeOwned>(data: &[u8]) -> Result<T, Error> {
    let mut decoder = rmp_serde::Deserializer::from_read_ref(data);
    decoder.set_max_depth(64);
    T::deserialize(&mut decoder).map_err(|_| Error::Invalid)
}

fn payload(out: &mut Bounded, tag: u8, value: impl Serialize) -> Result<(), Error> {
    out.bytes.push(tag);
    rmp_serde::encode::write(out, &value).map_err(|_| {
        if out.overflow {
            Error::TooLarge
        } else {
            Error::Encoding
        }
    })
}

struct Bounded {
    bytes: Vec<u8>,
    limit: usize,
    overflow: bool,
}
impl Bounded {
    fn append(&mut self, bytes: &[u8]) -> Result<(), Error> {
        if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
            self.overflow = true;
            return Err(Error::TooLarge);
        }
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }
}
impl std::io::Write for Bounded {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.append(bytes)
            .map_err(|_| std::io::ErrorKind::WriteZero)?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(feature = "http")]
pub(crate) fn bounded(out: Vec<u8>) -> Result<Bytes, Error> {
    if out.len() > MAX_FRAME_BYTES {
        Err(Error::TooLarge)
    } else {
        Ok(out.into())
    }
}

/// The binary projection profile admits only disclosed scalar values.
/// No internal version, principal posture, or secret carrier has a wire tag.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Scalar {
    Null,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Text(String),
    Entity([u8; 16]),
    Timestamp(i64),
    Decimal(String),
    Bytes(Bytes),
}

// v2-guard: plain-data
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectedRow {
    pub id: [u8; 16],
    pub fields: Vec<(u16, Scalar)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ProjectionValue {
    Params(Bytes),
    Page(Vec<ProjectedRow>),
    Enter { at: u32, row: ProjectedRow },
    Update(ProjectedRow),
    Leave([u8; 16]),
}
