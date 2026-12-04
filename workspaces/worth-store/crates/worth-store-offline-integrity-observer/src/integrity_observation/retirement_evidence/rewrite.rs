use super::super::copy_evidence::{observed_range, ObservedRedoMember};
use worth_store_physical_format::integrity_declarations::wal_payloads::PhysicalRewriteRedo;

#[derive(Clone)]
pub(super) struct RewriteFact {
    pub(super) source_root: u64,
    pub(super) result_root: u64,
    pub(super) extent: u64,
    pub(super) source_generation: u64,
    pub(super) destination_generation: u64,
    pub(super) source: (u64, u64, u64),
    pub(super) destination: (u64, u64, u64),
    pub(super) record: [u8; 24],
    pub(super) logical_bytes: u64,
}

impl RewriteFact {
    pub(super) fn decode(payload: &[u8], store: [u8; 16], lsn: (u64, u64)) -> Option<Self> {
        let member = ObservedRedoMember::decode(payload, store, lsn)?;
        let redo = PhysicalRewriteRedo::decode(member.redo, u64::MAX).ok()?;
        let arena = redo.extent_arena()?;
        let source_root = redo.source_root_generation();
        let result_root = redo.resulting_root_generation();
        let source_generation = redo.source_generation();
        let destination_generation = redo.destination_generation();
        let extent = redo.source_placement();
        let identity = redo.record_identity();
        let record: [u8; 24] = identity[..24].try_into().ok()?;
        if redo.group() != member.group
            || redo.page_lsn() != lsn.0
            || source_root == 0
            || source_root.checked_add(1) != Some(result_root)
            || source_generation == 0
            || source_generation.checked_add(1) != Some(destination_generation)
            || extent == 0
            || identity[24..] != [0; 8]
            || record[..16] == [0; 16]
            || record[16..] == [0; 8]
        {
            return None;
        }
        Some(Self {
            source_root,
            result_root,
            extent,
            source_generation,
            destination_generation,
            source: observed_range(arena.source()),
            destination: observed_range(arena.destination()),
            record,
            logical_bytes: u64::from(redo.source_length()),
        })
    }
}
