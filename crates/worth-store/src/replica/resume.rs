//! What a receiver resumes from, on the wire:
//! - `token || point` for its durable point whole,
//! - `token || point || held: u32 || tag (3 base | 4 extension)` for the first
//!   `held` parts of a multipart offer,
//! - `token || point || offer_digest: [u8; 32] || bits_len: u32 || bits || tag (5)`
//!   for a `have/need` bitset answering a blob inventory offer.
//!
//! Only a packet completing an offer carries the token for `point` itself;
//! multipart prefixes and `have/need` offers carry a distinct prefix token so
//! a partial receipt can never pass as a durable confirmation.

use super::extension::EXTENSION_OFFER;
use super::parts::{BASE_PART, EXTENSION_PART};
use super::ReplicaStore;
use crate::{Error, ReplicaPoint};

/// Maximum compact `have/need` bitset size (`32,768` chunks / 8 bits = 4 KiB).
const MAX_NEED_BITS_BYTES: usize = 4096;

/// A receiver's compact `have/need` bitset answering an offered blob inventory.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlobNeedResume {
    pub offer_digest: [u8; 32],
    pub bits: Vec<u8>,
}

/// A durable point whole, a held multipart prefix, or a `have/need` response
/// for the offered successor.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReplicaResume {
    pub point: ReplicaPoint,
    /// The source's token: for `point` itself when whole, else for a prefix.
    pub token: [u8; 32],
    pub held: Option<HeldParts>,
    pub need: Option<BlobNeedResume>,
}

/// The parts staged of an offer sent in parts, from its first.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HeldParts {
    pub parts: u32,
    /// A base, which a sender that lost the offer restarts; an extension it
    /// cannot resume retires the replica.
    pub base: bool,
}

impl ReplicaResume {
    /// Whether this resume confirms `point` whole (neither multipart prefix nor
    /// `have/need` inventory response).
    pub fn is_whole(&self) -> bool {
        self.held.is_none() && self.need.is_none()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = [self.token.as_slice(), &self.point.to_bytes()].concat();
        if let Some(held) = self.held {
            out.extend_from_slice(&held.parts.to_le_bytes());
            out.push(if held.base { BASE_PART } else { EXTENSION_PART });
        } else if let Some(need) = &self.need {
            out.extend_from_slice(&need.offer_digest);
            let len = u32::try_from(need.bits.len()).unwrap_or(u32::MAX);
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&need.bits);
            out.push(EXTENSION_OFFER);
        }
        out
    }

    /// Parses any wire form; the caller checks the token against `is_whole()`.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        let (token, body) = bytes.split_first_chunk::<32>().ok_or(Error::ReplicaRole)?;
        let (point, tail) = body.split_first_chunk::<44>().ok_or(Error::ReplicaRole)?;
        let (held, need) = match tail {
            [] => (None, None),
            [a, b, c, d, tag @ (BASE_PART | EXTENSION_PART)] => {
                let parts = u32::from_le_bytes([*a, *b, *c, *d]);
                let base = *tag == BASE_PART;
                (Some(HeldParts { parts, base }), None)
            }
            rest => {
                let Some((&EXTENSION_OFFER, body)) = rest.split_last() else {
                    return Err(Error::ReplicaRole);
                };
                let (digest, len_and_bits) =
                    body.split_first_chunk::<32>().ok_or(Error::ReplicaRole)?;
                let (len_bytes, bits) = len_and_bits
                    .split_first_chunk::<4>()
                    .ok_or(Error::ReplicaRole)?;
                let len = usize::try_from(u32::from_le_bytes(*len_bytes))
                    .map_err(|_| Error::ReplicaRole)?;
                if len > MAX_NEED_BITS_BYTES || bits.len() != len {
                    return Err(Error::ReplicaRole);
                }
                (
                    None,
                    Some(BlobNeedResume {
                        offer_digest: *digest,
                        bits: bits.to_vec(),
                    }),
                )
            }
        };
        Ok(Self {
            point: ReplicaPoint::from_bytes(point)?,
            token: *token,
            held,
            need,
        })
    }
}

impl ReplicaStore {
    /// The prefix or `have/need` response this replica holds for an offer,
    /// else its durable point whole, else nothing: a base is due.
    pub fn resume(&self) -> Result<Option<ReplicaResume>, Error> {
        if let Some(staged) = self.staged()? {
            return Ok(Some(staged));
        }
        Ok(self.point().map(|point| ReplicaResume {
            point,
            token: self.token(),
            held: None,
            need: None,
        }))
    }
}
