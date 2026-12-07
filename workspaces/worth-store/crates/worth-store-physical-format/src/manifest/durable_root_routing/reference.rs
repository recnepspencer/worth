use crate::PersistedRecordIdentity;

use super::{decode_identity, encode_identity, BlobManifestPresence};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManifestBlockReference {
    generation: u64,
    block: u64,
    level: u16,
    blob_manifests: BlobManifestPresence,
    checksum: u32,
    first: PersistedRecordIdentity,
    last: PersistedRecordIdentity,
}

impl ManifestBlockReference {
    pub fn new(
        generation: u64,
        block: u64,
        level: u16,
        checksum: u32,
        first: PersistedRecordIdentity,
        last: PersistedRecordIdentity,
    ) -> Option<Self> {
        (generation != 0 && block != 0 && first <= last).then_some(Self {
            generation,
            block,
            level,
            blob_manifests: BlobManifestPresence::Possible,
            checksum,
            first,
            last,
        })
    }

    pub(super) const fn with_blob_manifest_presence(
        mut self,
        presence: BlobManifestPresence,
    ) -> Self {
        self.blob_manifests = presence;
        self
    }

    pub const fn generation(self) -> u64 {
        self.generation
    }
    pub const fn block(self) -> u64 {
        self.block
    }
    pub const fn level(self) -> u16 {
        self.level
    }
    pub const fn checksum(self) -> u32 {
        self.checksum
    }
    pub const fn first(self) -> PersistedRecordIdentity {
        self.first
    }
    pub const fn last(self) -> PersistedRecordIdentity {
        self.last
    }

    /// Whether this subtree can contain a reclaim manifest. An old reference
    /// without a presence summary is conservatively treated as possible.
    pub const fn may_contain_blob_manifests(self) -> bool {
        matches!(self.blob_manifests, BlobManifestPresence::Possible)
    }

    /// Checks an observed reference against the claims carried in a
    /// selected reference. A conservative selection permits stronger evidence.
    pub fn matches_selection(mut self, selected: Self) -> bool {
        if selected.may_contain_blob_manifests() {
            self.blob_manifests = BlobManifestPresence::Possible;
        }
        self == selected
    }

    pub fn contains(self, record: PersistedRecordIdentity) -> bool {
        self.first <= record && record <= self.last
    }
}

pub(in crate::manifest) fn encode_reference(target: &mut [u8], reference: ManifestBlockReference) {
    target[..8].copy_from_slice(&reference.generation().to_le_bytes());
    target[8..16].copy_from_slice(&reference.block().to_le_bytes());
    target[16..18].copy_from_slice(&reference.level().to_le_bytes());
    target[18] = reference.blob_manifests as u8;
    target[19] = 0;
    target[20..24].copy_from_slice(&reference.checksum().to_le_bytes());
    encode_identity(&mut target[24..48], reference.first());
    encode_identity(&mut target[48..72], reference.last());
}

pub(in crate::manifest) fn decode_reference(bytes: &[u8]) -> Option<ManifestBlockReference> {
    if bytes[19] != 0 {
        return None;
    }
    let mut reference = ManifestBlockReference::new(
        u64::from_le_bytes(bytes[..8].try_into().ok()?),
        u64::from_le_bytes(bytes[8..16].try_into().ok()?),
        u16::from_le_bytes(bytes[16..18].try_into().ok()?),
        u32::from_le_bytes(bytes[20..24].try_into().ok()?),
        decode_identity(&bytes[24..48])?,
        decode_identity(&bytes[48..72])?,
    )?;
    reference.blob_manifests = BlobManifestPresence::from_code(bytes[18])?;
    Some(reference)
}
