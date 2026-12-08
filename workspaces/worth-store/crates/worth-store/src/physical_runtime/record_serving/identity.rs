use worth_store_physical_format::{store_namespace::StableStoreIdentity, PersistedRecordIdentity};

use super::RecordAppendDenial;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PhysicalRecordId(PersistedRecordIdentity);

impl PhysicalRecordId {
    pub const fn allocation_epoch(self) -> [u8; 16] {
        self.0.allocation_epoch()
    }

    pub const fn ordinal(self) -> u64 {
        self.0.ordinal()
    }

    pub(in crate::physical_runtime) const fn from_persisted(
        identity: PersistedRecordIdentity,
    ) -> Self {
        Self(identity)
    }

    pub(in crate::physical_runtime) const fn persisted(self) -> PersistedRecordIdentity {
        self.0
    }
}

/// Allocates a batch's identities under one fresh epoch that sorts after the
/// epoch of every record the planning root already routes (see
/// [`generation_ordered_allocation_epoch`]).
pub(super) fn allocate_candidate_record_identities(
    count: usize,
    manifest: &super::access::manifest_routing::ManifestReader<'_>,
    allocation: &crate::physical_runtime::cache::staging::OperationAllocationGrant,
) -> Result<Vec<PersistedRecordIdentity>, RecordAppendDenial> {
    if count == 0 || count > u64::MAX as usize {
        return Err(RecordAppendDenial::RecordIdentityExhausted);
    }
    let generation = successor_allocation_generation(manifest.root_generation())?;
    let mut suffix = [0_u8; 8];
    getrandom::fill(&mut suffix).map_err(|_| RecordAppendDenial::IdentityEntropyUnavailable)?;
    let allocation_epoch = generation_ordered_allocation_epoch(generation, suffix);
    let first_candidate = PersistedRecordIdentity::new(allocation_epoch, 1)
        .ok_or(RecordAppendDenial::IdentityEntropyUnavailable)?;
    let mut counters = super::access::manifest_routing::ManifestDiscoveryCounterSnapshot::default();
    if manifest
        .locate(allocation, first_candidate, &mut counters)
        .map_err(|_| RecordAppendDenial::PublishedLayoutDamaged)?
        .is_some()
    {
        return Err(RecordAppendDenial::IdentityEntropyUnavailable);
    }
    (1..=count as u64)
        .map(|ordinal| {
            PersistedRecordIdentity::new(allocation_epoch, ordinal)
                .ok_or(RecordAppendDenial::RecordIdentityExhausted)
        })
        .collect()
}

/// The generation the planning root's successor publishes. It is positive,
/// so an epoch it prefixes is never the all-zero epoch identities refuse.
const fn successor_allocation_generation(root_generation: u64) -> Result<u64, RecordAppendDenial> {
    match root_generation.checked_add(1) {
        Some(generation) => Ok(generation),
        None => Err(RecordAppendDenial::RecordIdentityExhausted),
    }
}

/// `generation` big-endian, then 8 random bytes. Identities order by epoch
/// first, and the planning root advances one generation per committed delta
/// and across reopen, so a commit's records sort after every record already
/// routed: the record routing tree only grows at its right edge, and the
/// records a tail-page copy-forward re-places share its rightmost leaves.
/// The random half keeps batches planned against the same root, or in forked
/// stores, distinct.
const fn generation_ordered_allocation_epoch(generation: u64, suffix: [u8; 8]) -> [u8; 16] {
    let prefix = generation.to_be_bytes();
    let mut epoch = [0_u8; 16];
    let mut index = 0;
    while index < 8 {
        epoch[index] = prefix[index];
        epoch[8 + index] = suffix[index];
        index += 1;
    }
    epoch
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExternalPhysicalRecordLocator {
    store: [u8; 16],
    record: PhysicalRecordId,
}

impl ExternalPhysicalRecordLocator {
    pub const fn new(store: StableStoreIdentity, record: PhysicalRecordId) -> Self {
        Self {
            store: store.bytes(),
            record,
        }
    }

    pub const fn store_identity_bytes(self) -> [u8; 16] {
        self.store
    }

    pub(super) const fn readmitted_record_id(self) -> PhysicalRecordId {
        self.record
    }

    pub const fn encode(self) -> [u8; 40] {
        let mut bytes = [0_u8; 40];
        let epoch = self.record.allocation_epoch();
        let ordinal = self.record.ordinal().to_le_bytes();
        let mut index = 0;
        while index < 16 {
            bytes[index] = self.store[index];
            index += 1;
        }
        index = 0;
        while index < 16 {
            bytes[16 + index] = epoch[index];
            index += 1;
        }
        index = 0;
        while index < 8 {
            bytes[32 + index] = ordinal[index];
            index += 1;
        }
        bytes
    }

    pub fn decode(bytes: [u8; 40]) -> Option<Self> {
        let store: [u8; 16] = bytes[..16].try_into().ok()?;
        if store == [0; 16] {
            return None;
        }
        let record = PersistedRecordIdentity::new(
            bytes[16..32].try_into().ok()?,
            u64::from_le_bytes(bytes[32..40].try_into().ok()?),
        )?;
        Some(Self {
            store,
            record: PhysicalRecordId::from_persisted(record),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUFFIXES: [[u8; 8]; 3] = [[0; 8], [0x5a; 8], [0xff; 8]];

    fn identity(generation: u64, suffix: [u8; 8], ordinal: u64) -> PersistedRecordIdentity {
        PersistedRecordIdentity::new(
            generation_ordered_allocation_epoch(generation, suffix),
            ordinal,
        )
        .expect("a positive generation never gives the all-zero epoch")
    }

    #[test]
    fn a_later_generation_orders_after_every_earlier_identity() {
        let crossings = [
            (1, 2),
            (255, 256),
            (0xff_ffff, 0x100_0000),
            (u64::MAX - 1, u64::MAX),
        ];
        for (earlier, later) in crossings {
            for earlier_suffix in SUFFIXES {
                for later_suffix in SUFFIXES {
                    assert!(
                        identity(earlier, earlier_suffix, u64::MAX)
                            < identity(later, later_suffix, 1),
                        "generation {earlier} must sort before {later}"
                    );
                }
            }
        }
    }

    /// The vectors of `vector_generation_*` in
    /// `specs/lean/generation_ordered_record_identity`.
    #[test]
    fn the_epoch_is_the_big_endian_generation_then_the_random_suffix() {
        let suffix = [9, 10, 11, 12, 13, 14, 15, 16];
        let vectors = [
            (1, [0, 0, 0, 0, 0, 0, 0, 1]),
            (256, [0, 0, 0, 0, 0, 0, 1, 0]),
            (0x0102_0304_0506_0708, [1, 2, 3, 4, 5, 6, 7, 8]),
            (u64::MAX, [255; 8]),
        ];
        for (generation, prefix) in vectors {
            let epoch = generation_ordered_allocation_epoch(generation, suffix);
            assert_eq!(epoch[..8], prefix);
            assert_eq!(epoch[8..], suffix);
        }
    }

    #[test]
    fn the_successor_generation_is_positive_and_fails_closed_at_u64_max() {
        let first = successor_allocation_generation(0).unwrap();
        assert_eq!(first, 1);
        identity(first, [0; 8], 1);
        assert_eq!(
            successor_allocation_generation(u64::MAX - 1).unwrap(),
            u64::MAX
        );
        assert!(matches!(
            successor_allocation_generation(u64::MAX),
            Err(RecordAppendDenial::RecordIdentityExhausted)
        ));
    }
}
