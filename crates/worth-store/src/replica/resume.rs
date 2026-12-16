//! What a receiver resumes from, on the wire: `token || point` for its
//! durable point, or `token || point || held: u32 || tag (3 base | 4
//! extension)` for the first `held` parts of the offer for `point`. The
//! token is the source's own, as its packets carried it, so a source that
//! checks it never confirms progress it did not offer. A source gives a
//! packet that completes its offer ([`crate::ReplicaTransfer::completes`])
//! a token for `point` itself and an earlier part a distinct token for a
//! held prefix, so a prefix receipt cut down to `token || point` fails.
use super::parts::{BASE_PART, EXTENSION_PART};
use super::ReplicaStore;
use crate::{Error, ReplicaPoint};

/// A durable point whole, or a prefix of an offer sent in parts that this
/// replica holds, which asks the sender to continue from part `held`.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReplicaResume {
    pub point: ReplicaPoint,
    /// The source's token: for `point` itself without `held`, else for a
    /// held prefix of its offer.
    pub token: [u8; 32],
    pub held: Option<HeldParts>,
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
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = [self.token.as_slice(), &self.point.to_bytes()].concat();
        if let Some(held) = self.held {
            out.extend_from_slice(&held.parts.to_le_bytes());
            out.push(if held.base { BASE_PART } else { EXTENSION_PART });
        }
        out
    }

    /// Parses either form; the caller checks the token.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        let (token, body) = bytes.split_first_chunk::<32>().ok_or(Error::ReplicaRole)?;
        let (point, held) = match body.split_first_chunk::<44>() {
            Some((point, [])) => (point, None),
            Some((point, [a, b, c, d, tag @ (BASE_PART | EXTENSION_PART)])) => {
                let parts = u32::from_le_bytes([*a, *b, *c, *d]);
                let base = *tag == BASE_PART;
                (point, Some(HeldParts { parts, base }))
            }
            _ => return Err(Error::ReplicaRole),
        };
        Ok(Self {
            point: ReplicaPoint::from_bytes(point)?,
            token: *token,
            held,
        })
    }
}

impl ReplicaStore {
    /// The prefix this replica holds of an offer sent in parts, else its
    /// durable point whole, else nothing: a base is due.
    pub fn resume(&self) -> Result<Option<ReplicaResume>, Error> {
        if let Some(staged) = self.staged()? {
            return Ok(Some(staged));
        }
        Ok(self.point().map(|point| ReplicaResume {
            point,
            token: self.token(),
            held: None,
        }))
    }
}
