// Family 4: scan_chunks requires an admitted RegionChunkDirectory, not a raw ChunkKindAdjacencySummary.
use worth_relational_storage::internal_port::identity::data::KindId;
use worth_relational_storage::internal_port::storage::residency::chunked::canonical_read::ChunkResidency;
use worth_relational_storage::internal_port::storage::residency::chunked::chunk_summary::ChunkKindAdjacencySummary;
use worth_relational_storage::internal_port::storage::residency::chunked::member_io::ChunkMemberSource;
use worth_relational_storage::internal_port::storage::residency::chunked::slot_range::SlotDomain;
use worth_relational_storage::internal_port::storage::residency::chunked::summary_scan::{
    scan_chunks, ChunkScan, ScanPruning,
};

pub fn scan_with_unauthenticated_summary(
    summary: &ChunkKindAdjacencySummary,
    residency: &ChunkResidency,
    source: &dyn ChunkMemberSource,
) {
    let scan: fn(_, _, _, _, _, _) -> _ = scan_chunks;
    let _ = scan(
        summary,
        residency,
        source,
        SlotDomain::Entity,
        ChunkScan::HeadKind(KindId(1)),
        ScanPruning::Summaries,
    );
}

fn main() {}
