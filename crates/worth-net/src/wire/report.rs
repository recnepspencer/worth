//! WorthBin v1 report records. The registered name is the channel id.
//! Integers are big endian. Enrollment and each report carry a u16-sized
//! UTF-8 id. Reports add a u64 sequence and a u16-sized canonical column.
//! A receipt is exactly the sequence and one disposition byte.
use crate::{lease, Error, WorthBin, WorthFrame, MAX_FRAME_BYTES};
use worth_query_host::ReportStatus;

const ENROLL: u8 = 16;
const REPORT: u8 = 17;
const RECEIPT: u8 = 18;

pub(crate) enum Packet {
    Frame(WorthFrame),
    Replica(Vec<u8>),
    Enroll(String),
    Report(String, u64, Vec<u8>),
    Receipt(u64, ReportStatus),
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

impl Packet {
    pub fn decode(data: &[u8]) -> Result<Self, Error> {
        match data {
            [1, 19, body @ ..] => Ok(Self::Replica(body.to_vec())),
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
            [1, RECEIPT, body @ ..] => {
                let (seq, code) = sequence(body)?;
                Ok(Self::Receipt(
                    seq,
                    match code {
                        [1] => ReportStatus::Accepted,
                        [2] => ReportStatus::Duplicate,
                        [3] => ReportStatus::Superseded,
                        _ => return Err(Error::Invalid),
                    },
                ))
            }
            _ => Ok(Self::Frame(WorthBin::decode(data)?)),
        }
    }
}
