//! Versioned point-to-point messages. Only the authenticated peer supplies
//! the sender. Neither a principal nor a learner is a transport endpoint.
use super::{AppendRequest, ClusterSnapshot, DurableMatch, RequestVote, Vote};
use crate::little_endian::{LeReader, LeWriter};
use crate::{BlobId, Error, LogCoord, MemberKey};

pub(super) enum Request {
    Vote(RequestVote),
    Append(AppendRequest),
    Object(BlobId, Vec<u8>),
    Snapshot(ClusterSnapshot),
    Handoff(u64, LogCoord),
    Clock(u64, u64),
}
pub(super) enum Reply {
    Vote(Vote),
    Match(DurableMatch),
    Reject(u64, u64),
    Done,
    Elected(u64, LogCoord),
    Clock(u64, u64),
    ClockAhead,
}

const MAGIC: &[u8] = b"WV01";
// Admission for live replication is deliberately smaller than the
// snapshot transport. An accepted entry must fit *one* peer call.
pub(super) const LIVE_PACKET: usize = 64 << 10;
const COMMON: usize = MAGIC.len() + 32 + 1;
pub(super) const OBJECT_BYTES: usize = LIVE_PACKET - COMMON - 32;
pub(super) const ENTRY_BYTES: usize = LIVE_PACKET - COMMON - 3 * 8 - (2 * 8 + 32);
pub const LIMIT: usize = (32 << 20) + 256;

fn reader(bytes: &[u8]) -> Result<LeReader<'_>, Error> {
    if bytes.len() > LIMIT {
        return Err(Error::ForeignCommit);
    }
    let mut r = LeReader::new("voter message", bytes);
    r.expect(MAGIC, "voter version")?;
    Ok(r)
}
impl Request {
    pub(super) fn encode(&self, config: [u8; 32]) -> Vec<u8> {
        let mut w = LeWriter::default();
        w.bytes(MAGIC).bytes(&config);
        match self {
            Self::Vote(v) => {
                w.u8(1).u64(v.term);
                v.last.write(&mut w);
            }
            Self::Append(a) => {
                w.u8(2).u64(a.term).u64(a.id).u64(a.committed);
                a.prev.write(&mut w);
                if let Some(bytes) = &a.entry {
                    w.bytes(bytes);
                }
            }
            Self::Object(id, bytes) => {
                w.u8(3).bytes(&id.to_bytes()).bytes(bytes);
            }
            Self::Snapshot(d) => {
                w.u8(4).u64(d.floor).bytes(&d.image.to_bytes());
                d.point.write(&mut w);
            }
            Self::Clock(term, floor) => {
                w.u8(11).u64(*term).u64(*floor);
            }
            Self::Handoff(term, point) => {
                w.u8(5).u64(*term);
                point.write(&mut w);
            }
        }
        w.finish()
    }
    pub(super) fn decode(from: MemberKey, config: [u8; 32], bytes: &[u8]) -> Result<Self, Error> {
        let mut r = reader(bytes)?;
        if r.array()? != config {
            return Err(Error::ForeignCommit);
        }
        let request = match r.u8()? {
            1 => Self::Vote(RequestVote {
                config,
                candidate: from,
                term: r.u64()?,
                last: LogCoord::read(&mut r)?,
            }),
            2 => {
                let term = r.u64()?;
                let id = r.u64()?;
                let committed = r.u64()?;
                let prev = LogCoord::read(&mut r)?;
                let entry = if r.rest().is_empty() {
                    None
                } else {
                    Some(r.take(r.rest().len())?.into())
                };
                Self::Append(AppendRequest {
                    config,
                    leader: from,
                    term,
                    id,
                    prev,
                    entry,
                    committed,
                })
            }
            3 => Self::Object(
                BlobId::from_bytes(r.array()?),
                r.take(r.rest().len())?.to_vec(),
            ),
            4 => Self::Snapshot(ClusterSnapshot {
                config,
                source: from,
                floor: r.u64()?,
                image: BlobId::from_bytes(r.array()?),
                point: LogCoord::read(&mut r)?,
            }),
            11 => Self::Clock(r.u64()?, r.u64()?),
            5 => Self::Handoff(r.u64()?, LogCoord::read(&mut r)?),
            _ => return Err(Error::ForeignCommit),
        };
        r.end()?;
        Ok(request)
    }
}
impl Reply {
    pub(super) fn encode(&self, config: [u8; 32]) -> Vec<u8> {
        let mut w = LeWriter::default();
        w.bytes(MAGIC).bytes(&config);
        match self {
            Self::Vote(v) => {
                w.u8(6)
                    .u64(v.term)
                    .bytes(&v.candidate)
                    .u8(u8::from(v.granted));
            }
            Self::Match(m) => {
                w.u8(7).u64(m.term).bytes(&m.leader).u64(m.id);
                m.point.write(&mut w);
            }
            Self::Reject(term, last) => {
                w.u8(8).u64(*term).u64(*last);
            }
            Self::Elected(term, point) => {
                w.u8(10).u64(*term);
                point.write(&mut w);
            }
            Self::Clock(term, floor) => {
                w.u8(12).u64(*term).u64(*floor);
            }
            Self::ClockAhead => {
                w.u8(13);
            }
            Self::Done => {
                w.u8(9);
            }
        }
        w.finish()
    }
    pub(super) fn decode(member: MemberKey, config: [u8; 32], bytes: &[u8]) -> Result<Self, Error> {
        let mut r = reader(bytes)?;
        if r.array()? != config {
            return Err(Error::ForeignCommit);
        }
        let reply = match r.u8()? {
            6 => Self::Vote(Vote {
                config,
                member,
                term: r.u64()?,
                candidate: r.array()?,
                granted: match r.u8()? {
                    0 => false,
                    1 => true,
                    _ => return Err(Error::ForeignCommit),
                },
            }),
            7 => Self::Match(DurableMatch {
                config,
                member,
                term: r.u64()?,
                leader: r.array()?,
                id: r.u64()?,
                point: LogCoord::read(&mut r)?,
            }),
            8 => Self::Reject(r.u64()?, r.u64()?),
            9 => Self::Done,
            12 => Self::Clock(r.u64()?, r.u64()?),
            13 => Self::ClockAhead,
            10 => Self::Elected(r.u64()?, LogCoord::read(&mut r)?),
            _ => return Err(Error::ForeignCommit),
        };
        r.end()?;
        Ok(reply)
    }
}
