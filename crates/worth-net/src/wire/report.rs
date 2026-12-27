//! WorthBin v1 report records. The registered name is the channel id.
//! Integers are big endian. Enrollment and each report carry a u16-sized
//! UTF-8 id. Reports add a u64 sequence and a u16-sized canonical column.
//! A receipt is exactly the sequence and one disposition byte.
use crate::{lease, Error, WorthBin, WorthFrame, MAX_FRAME_BYTES};
use worth_query_host::ReportStatus;

const ENROLL: u8 = 16;
const REPORT: u8 = 17;
const RECEIPT: u8 = 18;

pub(crate) enum ClientFrame {
    Subscribe {
        path: String,
        params: crate::ProjectionValue,
    },
    Resume {
        path: String,
        params: crate::ProjectionValue,
        cursor: String,
    },
    Credit {
        stream: u32,
        frames: u16,
    },
    KeepAlive,
    Unsubscribe,
    Replica(Vec<u8>),
    Enroll(String),
    Report(String, u64, Vec<u8>),
}
pub(crate) enum Delivery {
    Reset {
        page: crate::ProjectionValue,
        cursor: String,
    },
    Delta {
        changes: Vec<crate::ProjectionValue>,
        cursor: String,
    },
    UpToDate(String),
    /// A blob or acknowledgement supplied verbatim to an active subscriber.
    Payload(WorthFrame),
    PageTooLarge,
    Withdraw,
    Revoked,
}
pub(crate) enum ServerFrame {
    Delivery(Delivery),
    Replica(Vec<u8>),
    Receipt(Packet),
}

fn size(n: usize) -> Result<[u8; 2], Error> {
    Ok(u16::try_from(n).map_err(|_| Error::TooLarge)?.to_be_bytes())
}

pub(crate) fn packet(tag: u8, parts: &[&[u8]]) -> Result<Vec<u8>, Error> {
    let len = 2 + parts.iter().map(|p| p.len()).sum::<usize>();
    if len > MAX_FRAME_BYTES - 2 {
        return Err(Error::TooLarge);
    }
    let mut data = Vec::with_capacity(len + 2);
    data.extend(size(len)?);
    data.extend([1, tag]);
    for part in parts {
        data.extend_from_slice(part);
    }
    Ok(data)
}

pub(crate) fn audience(cert: &[u8], channel: &str) -> [u8; 32] {
    lease::digest(&[b"worth/1 report", cert, channel.as_bytes()])
}

pub(crate) fn enroll(name: &str) -> Result<Vec<u8>, Error> {
    packet(ENROLL, &[&size(name.len())?, name.as_bytes()])
}

pub(crate) fn report(name: &str, sequence: u64, value: &[u8]) -> Result<Vec<u8>, Error> {
    packet(
        REPORT,
        &[
            &size(name.len())?,
            name.as_bytes(),
            &sequence.to_be_bytes(),
            &size(value.len())?,
            value,
        ],
    )
}

pub(crate) fn receipt(sequence: u64, status: ReportStatus) -> Result<Vec<u8>, Error> {
    let code = match status {
        ReportStatus::Accepted => 1,
        ReportStatus::Duplicate => 2,
        ReportStatus::Superseded => 3,
    };
    packet(RECEIPT, &[&sequence.to_be_bytes(), &[code]])
}

fn field(data: &[u8]) -> Result<(&[u8], &[u8]), Error> {
    let [hi, lo, rest @ ..] = data else {
        return Err(Error::Invalid);
    };
    rest.split_at_checked(usize::from(u16::from_be_bytes([*hi, *lo])))
        .ok_or(Error::Invalid)
}

fn sequence(data: &[u8]) -> Result<(u64, &[u8]), Error> {
    let (seq, tail) = data.split_first_chunk::<8>().ok_or(Error::Invalid)?;
    match u64::from_be_bytes(*seq) {
        0 => Err(Error::Invalid),
        n => Ok((n, tail)),
    }
}

impl ClientFrame {
    pub fn decode(data: &[u8]) -> Result<Self, Error> {
        match data {
            [1, 19, body @ ..] => Ok(Self::Replica(body.to_vec())),
            [1, RECEIPT, ..] => Err(Error::Invalid),
            [1, tag @ (ENROLL | REPORT), body @ ..] => {
                let (name, tail) = field(body)?;
                let channel = std::str::from_utf8(name).map_err(|_| Error::Invalid)?;
                if channel.is_empty() {
                    return Err(Error::Invalid);
                }
                if *tag == ENROLL && tail.is_empty() {
                    return Ok(Self::Enroll(channel.to_owned()));
                }
                let (seq, payload) = sequence(tail)?;
                let (value, rest) = field(payload)?;
                if *tag != REPORT || !rest.is_empty() {
                    return Err(Error::Invalid);
                }
                Ok(Self::Report(channel.to_owned(), seq, value.to_vec()))
            }
            _ => match WorthBin::decode(data)? {
                WorthFrame::Subscribe { path, params } => Ok(Self::Subscribe { path, params }),
                WorthFrame::Resume {
                    path,
                    params,
                    cursor,
                } => Ok(Self::Resume {
                    path,
                    params,
                    cursor,
                }),
                WorthFrame::Credit { stream, frames } => Ok(Self::Credit { stream, frames }),
                WorthFrame::KeepAlive => Ok(Self::KeepAlive),
                WorthFrame::Unsubscribe => Ok(Self::Unsubscribe),
                WorthFrame::Reset { .. }
                | WorthFrame::Delta { .. }
                | WorthFrame::Ack { .. }
                | WorthFrame::BlobChunk(_)
                | WorthFrame::UpToDate { .. }
                | WorthFrame::Revoked
                | WorthFrame::PageTooLarge
                | WorthFrame::Withdraw
                | WorthFrame::Action { .. }
                | WorthFrame::Answer(_) => Err(Error::Invalid),
            },
        }
    }
}
impl ServerFrame {
    pub fn decode(data: &[u8]) -> Result<Self, Error> {
        match data {
            [1, 19, body @ ..] => Ok(Self::Replica(body.to_vec())),
            [1, ENROLL | REPORT, ..] => Err(Error::Invalid),
            [1, RECEIPT, body @ ..] => Ok(Self::Receipt(Packet::decode(body)?)),
            _ => Ok(Self::Delivery(match WorthBin::decode(data)? {
                WorthFrame::Reset { page, cursor } => Delivery::Reset { page, cursor },
                WorthFrame::Delta { changes, cursor } => Delivery::Delta { changes, cursor },
                WorthFrame::UpToDate { cursor } => Delivery::UpToDate(cursor),
                frame @ (WorthFrame::Ack { .. } | WorthFrame::BlobChunk(_)) => {
                    Delivery::Payload(frame)
                }
                WorthFrame::PageTooLarge => Delivery::PageTooLarge,
                WorthFrame::Withdraw => Delivery::Withdraw,
                WorthFrame::Revoked => Delivery::Revoked,
                WorthFrame::Credit { .. }
                | WorthFrame::KeepAlive
                | WorthFrame::Answer(_)
                | WorthFrame::Subscribe { .. }
                | WorthFrame::Unsubscribe
                | WorthFrame::Resume { .. }
                | WorthFrame::Action { .. } => return Err(Error::Invalid),
            })),
        }
    }
}

/// A report receipt after checking both its sequence and disposition.
pub(crate) struct Packet {
    pub sequence: u64,
    pub status: ReportStatus,
}
impl Packet {
    fn decode(body: &[u8]) -> Result<Self, Error> {
        let (sequence, code) = sequence(body)?;
        let status = match code {
            [1] => ReportStatus::Accepted,
            [2] => ReportStatus::Duplicate,
            [3] => ReportStatus::Superseded,
            _ => return Err(Error::Invalid),
        };
        Ok(Self { sequence, status })
    }
}
