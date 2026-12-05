//! Separately versioned record-preserving rewrite redo.
//!
//! This payload is not a reinterpretation of `store.physical.wal.canonical-redo.v3`.

use worth_foundational_identities::facade::CanonicalDigestId;
mod arena;
pub use arena::PhysicalExtentArenaRewrite;

pub const REWRITE_REDO_DOMAIN: &[u8] = b"store.physical.rewrite-redo.v2";

const BODY_BYTES: usize = 280;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalRewriteRedo {
    operation: CanonicalDigestId,
    group: CanonicalDigestId,
    source_root_generation: u64,
    source_generation: u64,
    source_offset: u64,
    source_length: u32,
    source_digest: CanonicalDigestId,
    destination_generation: u64,
    destination_offset: u64,
    destination_length: u32,
    page_lsn: u64,
    record_identity: CanonicalDigestId,
    source_placement: u64,
    destination_placement: u64,
    candidate_bytes: u64,
    resulting_root_generation: u64,
    extent_arena: Option<PhysicalExtentArenaRewrite>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalRewriteRedoDenial {
    WrongDomain,
    Truncated,
    TrailingBytes,
    LengthMismatch,
    CandidateLimit,
    ArenaRange,
}

impl PhysicalRewriteRedo {
    pub fn new(
        operation: [u8; 32],
        group: [u8; 32],
        source_root_generation: u64,
        source_generation: u64,
        source_offset: u64,
        source_length: u32,
        source_digest: [u8; 32],
        destination_generation: u64,
        destination_offset: u64,
        page_lsn: u64,
        record_identity: [u8; 32],
        source_placement: u64,
        destination_placement: u64,
        resulting_root_generation: u64,
    ) -> Option<Self> {
        if source_length == 0 {
            return None;
        }
        Some(Self {
            operation: CanonicalDigestId::new(operation),
            group: CanonicalDigestId::new(group),
            source_root_generation,
            source_generation,
            source_offset,
            source_length,
            source_digest: CanonicalDigestId::new(source_digest),
            destination_generation,
            destination_offset,
            destination_length: source_length,
            page_lsn,
            record_identity: CanonicalDigestId::new(record_identity),
            source_placement,
            destination_placement,
            candidate_bytes: u64::from(source_length),
            resulting_root_generation,
            extent_arena: None,
        })
    }

    pub const fn operation(self) -> [u8; 32] {
        *self.operation.bytes()
    }
    pub fn with_extent_arena(mut self, ranges: PhysicalExtentArenaRewrite) -> Option<Self> {
        if self.source_placement != self.destination_placement {
            return None;
        }
        self.extent_arena = Some(ranges);
        Some(self)
    }
    pub const fn extent_arena(self) -> Option<PhysicalExtentArenaRewrite> {
        self.extent_arena
    }

    pub const fn group(self) -> [u8; 32] {
        *self.group.bytes()
    }

    pub const fn source_root_generation(self) -> u64 {
        self.source_root_generation
    }

    pub const fn source_generation(self) -> u64 {
        self.source_generation
    }

    pub const fn source_offset(self) -> u64 {
        self.source_offset
    }

    pub const fn source_length(self) -> u32 {
        self.source_length
    }

    pub const fn source_digest(self) -> [u8; 32] {
        *self.source_digest.bytes()
    }

    pub const fn destination_generation(self) -> u64 {
        self.destination_generation
    }

    pub const fn destination_offset(self) -> u64 {
        self.destination_offset
    }

    pub const fn destination_length(self) -> u32 {
        self.destination_length
    }

    pub const fn page_lsn(self) -> u64 {
        self.page_lsn
    }

    pub const fn record_identity(self) -> [u8; 32] {
        *self.record_identity.bytes()
    }

    pub const fn source_placement(self) -> u64 {
        self.source_placement
    }

    pub const fn destination_placement(self) -> u64 {
        self.destination_placement
    }

    pub const fn candidate_bytes(self) -> u64 {
        self.candidate_bytes
    }

    pub const fn with_page_lsn(mut self, page_lsn: u64) -> Self {
        self.page_lsn = page_lsn;
        self
    }

    pub const fn with_group(mut self, group: [u8; 32]) -> Self {
        self.group = CanonicalDigestId::new(group);
        self
    }

    pub const fn resulting_root_generation(self) -> u64 {
        self.resulting_root_generation
    }

    pub fn encode(self) -> Vec<u8> {
        let mut encoded = Vec::with_capacity(8 + REWRITE_REDO_DOMAIN.len() + BODY_BYTES);
        write_field(&mut encoded, REWRITE_REDO_DOMAIN);
        encoded.extend_from_slice(self.operation.bytes());
        encoded.extend_from_slice(self.group.bytes());
        encoded.extend_from_slice(&self.source_root_generation.to_le_bytes());
        encoded.extend_from_slice(&self.source_generation.to_le_bytes());
        encoded.extend_from_slice(&self.source_offset.to_le_bytes());
        encoded.extend_from_slice(&self.source_length.to_le_bytes());
        encoded.extend_from_slice(self.source_digest.bytes());
        encoded.extend_from_slice(&self.destination_generation.to_le_bytes());
        encoded.extend_from_slice(&self.destination_offset.to_le_bytes());
        encoded.extend_from_slice(&self.destination_length.to_le_bytes());
        encoded.extend_from_slice(&self.page_lsn.to_le_bytes());
        encoded.extend_from_slice(self.record_identity.bytes());
        encoded.extend_from_slice(&self.source_placement.to_le_bytes());
        encoded.extend_from_slice(&self.destination_placement.to_le_bytes());
        encoded.extend_from_slice(&self.candidate_bytes.to_le_bytes());
        encoded.extend_from_slice(&self.resulting_root_generation.to_le_bytes());
        arena::encode(&mut encoded, self.extent_arena);
        encoded
    }

    pub fn decode(
        bytes: &[u8],
        maximum_candidate_bytes: u64,
    ) -> Result<Self, PhysicalRewriteRedoDenial> {
        let mut cursor = bytes;
        let domain = take_field(&mut cursor)?;
        if domain != REWRITE_REDO_DOMAIN {
            return Err(PhysicalRewriteRedoDenial::WrongDomain);
        }
        if cursor.len() != BODY_BYTES {
            return Err(if cursor.len() < BODY_BYTES {
                PhysicalRewriteRedoDenial::Truncated
            } else {
                PhysicalRewriteRedoDenial::TrailingBytes
            });
        }
        let redo = Self {
            operation: CanonicalDigestId::new(take_array(&mut cursor)?),
            group: CanonicalDigestId::new(take_array(&mut cursor)?),
            source_root_generation: take_u64(&mut cursor)?,
            source_generation: take_u64(&mut cursor)?,
            source_offset: take_u64(&mut cursor)?,
            source_length: take_u32(&mut cursor)?,
            source_digest: CanonicalDigestId::new(take_array(&mut cursor)?),
            destination_generation: take_u64(&mut cursor)?,
            destination_offset: take_u64(&mut cursor)?,
            destination_length: take_u32(&mut cursor)?,
            page_lsn: take_u64(&mut cursor)?,
            record_identity: CanonicalDigestId::new(take_array(&mut cursor)?),
            source_placement: take_u64(&mut cursor)?,
            destination_placement: take_u64(&mut cursor)?,
            candidate_bytes: take_u64(&mut cursor)?,
            resulting_root_generation: take_u64(&mut cursor)?,
            extent_arena: arena::decode(&mut cursor)?,
        };
        if !cursor.is_empty() {
            return Err(PhysicalRewriteRedoDenial::TrailingBytes);
        }
        if redo.source_length == 0
            || redo.source_length != redo.destination_length
            || u64::from(redo.destination_length) != redo.candidate_bytes
        {
            return Err(PhysicalRewriteRedoDenial::LengthMismatch);
        }
        if redo.extent_arena.is_some() && redo.source_placement != redo.destination_placement {
            return Err(PhysicalRewriteRedoDenial::ArenaRange);
        }
        if redo.candidate_bytes > maximum_candidate_bytes {
            return Err(PhysicalRewriteRedoDenial::CandidateLimit);
        }
        Ok(redo)
    }
}

fn write_field(target: &mut Vec<u8>, bytes: &[u8]) {
    target.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    target.extend_from_slice(bytes);
}

fn take_field<'a>(cursor: &mut &'a [u8]) -> Result<&'a [u8], PhysicalRewriteRedoDenial> {
    let length =
        usize::try_from(take_u64(cursor)?).map_err(|_| PhysicalRewriteRedoDenial::Truncated)?;
    if cursor.len() < length {
        return Err(PhysicalRewriteRedoDenial::Truncated);
    }
    let (field, rest) = cursor.split_at(length);
    *cursor = rest;
    Ok(field)
}

fn take_array<const N: usize>(cursor: &mut &[u8]) -> Result<[u8; N], PhysicalRewriteRedoDenial> {
    if cursor.len() < N {
        return Err(PhysicalRewriteRedoDenial::Truncated);
    }
    let mut array = [0; N];
    array.copy_from_slice(&cursor[..N]);
    *cursor = &cursor[N..];
    Ok(array)
}

fn take_u64(cursor: &mut &[u8]) -> Result<u64, PhysicalRewriteRedoDenial> {
    Ok(u64::from_le_bytes(take_array(cursor)?))
}

fn take_u32(cursor: &mut &[u8]) -> Result<u32, PhysicalRewriteRedoDenial> {
    Ok(u32::from_le_bytes(take_array(cursor)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> PhysicalRewriteRedo {
        PhysicalRewriteRedo::new(
            [1; 32], [2; 32], 4, 7, 128, 32, [9; 32], 8, 256, 11, [3; 32], 128, 256, 5,
        )
        .unwrap()
    }

    #[test]
    fn a_rewrite_payload_round_trips_without_becoming_canonical_redo() {
        let encoded = sample().encode();
        assert!(encoded
            .windows(REWRITE_REDO_DOMAIN.len())
            .any(|window| window == REWRITE_REDO_DOMAIN));
        assert!(!encoded
            .windows(b"store.physical.wal.canonical-redo.v3".len())
            .any(|window| { window == b"store.physical.wal.canonical-redo.v3" }));
        assert_eq!(PhysicalRewriteRedo::decode(&encoded, 32).unwrap(), sample());
        assert_eq!(
            PhysicalRewriteRedo::decode(&encoded, 31),
            Err(PhysicalRewriteRedoDenial::CandidateLimit)
        );
        let mut unknown = encoded.clone();
        unknown[8] ^= 1;
        assert_eq!(
            PhysicalRewriteRedo::decode(&unknown, 32),
            Err(PhysicalRewriteRedoDenial::WrongDomain)
        );
        assert_eq!(
            PhysicalRewriteRedo::decode(&encoded[..encoded.len() - 1], 32),
            Err(PhysicalRewriteRedoDenial::Truncated)
        );
    }

    #[test]
    fn extent_rewrite_carries_both_independent_arena_routes() {
        let range = |arena, offset| {
            crate::ExtentArenaRange::new(crate::ExtentArenaId::new(arena).unwrap(), offset, 20480)
                .unwrap()
        };
        let source = range(3, 4096);
        let destination = range(8, 8192);
        let routes = PhysicalExtentArenaRewrite::new(source, destination, 4096).unwrap();
        let redo = PhysicalRewriteRedo::new(
            [1; 32], [2; 32], 4, 7, 0, 32, [9; 32], 8, 0, 11, [3; 32], 41, 41, 5,
        )
        .unwrap()
        .with_extent_arena(routes)
        .unwrap();
        let encoded = redo.encode();
        assert_eq!(PhysicalRewriteRedo::decode(&encoded, 32).unwrap(), redo);
        let extension = &encoded[encoded.len() - 64..];
        assert_eq!(&extension[8..16], &3_u64.to_le_bytes());
        assert_eq!(&extension[32..40], &8_u64.to_le_bytes());
        assert_eq!(&extension[56..64], &4096_u64.to_le_bytes());
        assert!(PhysicalExtentArenaRewrite::new(source, range(3, 8192), 4096).is_none());
        assert!(sample().with_extent_arena(routes).is_none());
        let mut malformed = encoded;
        let alignment = malformed.len() - 8;
        malformed[alignment..].copy_from_slice(&3_u64.to_le_bytes());
        assert_eq!(
            PhysicalRewriteRedo::decode(&malformed, 32),
            Err(PhysicalRewriteRedoDenial::ArenaRange)
        );
    }
}
