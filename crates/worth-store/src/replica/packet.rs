//! Framed replica transfer packet envelope and wire bounds.

use worth_id::usize_to_u64;

use crate::little_endian::{LeReader, LeWriter};
use crate::{Error, ReplicaPoint};

pub struct ReplicaTransfer {
    point: ReplicaPoint,
    bytes: Vec<u8>,
    completes: bool,
}

impl ReplicaTransfer {
    /// The largest packet; a larger stream travels in parts.
    pub const MAX_BYTES: usize = 32 << 20;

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
