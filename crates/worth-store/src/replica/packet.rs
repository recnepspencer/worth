//! Framed replica transfer packet envelope and wire bounds.

use worth_id::usize_to_u64;

use crate::kernel::MAX_PROTOCOL_COMMIT_BYTES;
use crate::little_endian::{LeReader, LeWriter};
use crate::{Error, RecoveryLimits, ReplicaPoint};

const MAX_PARTS: u64 = 32768;

pub struct ReplicaTransfer {
    point: ReplicaPoint,
    bytes: Vec<u8>,
    completes: bool,
}

impl ReplicaTransfer {
    /// The largest packet; a larger stream travels in parts.
    pub const MAX_BYTES: usize = 32 << 20;

    /// Bounds a whole base or extension stream, however many parts carry it.
    pub fn limits() -> RecoveryLimits {
        RecoveryLimits {
            max_parts: MAX_PARTS,
            max_bytes: MAX_PROTOCOL_COMMIT_BYTES,
            max_logical_bytes: MAX_PROTOCOL_COMMIT_BYTES,
            ..RecoveryLimits::default()
        }
    }

    pub fn point(&self) -> ReplicaPoint {
        self.point
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    /// Whether this packet completes its offer: a whole offer or its last
    /// part. Only such a packet may carry the source's evidence for
    /// `point` itself; an earlier part or `have/need` offer carries evidence
    /// for a prefix, so a partial receipt can never pass as whole confirmation.
    pub fn completes(&self) -> bool {
        self.completes
    }

    /// The largest stream one offer packs, however many parts carry it.
    pub fn max_stream_bytes() -> u64 {
        super::parts::max_stream_bytes()
    }

    pub(super) fn finish(
        point: ReplicaPoint,
        out: LeWriter,
        completes: bool,
    ) -> Result<Self, Error> {
        let bytes = out.finish_with_crc();
        bound(bytes.len())?;
        Ok(Self {
            point,
            bytes,
            completes,
        })
    }
}

fn bound(n: usize) -> Result<(), Error> {
    if n > ReplicaTransfer::MAX_BYTES {
        return Err(Error::TooLarge {
            bytes: usize_to_u64(n),
            limit: usize_to_u64(ReplicaTransfer::MAX_BYTES),
        });
    }
    Ok(())
}

pub(super) fn open(bytes: &[u8]) -> Result<(u8, LeReader<'_>), Error> {
    bound(bytes.len())?;
    let mut input = LeReader::checked("replica transfer", bytes)?;
    Ok((input.u8()?, input))
}
