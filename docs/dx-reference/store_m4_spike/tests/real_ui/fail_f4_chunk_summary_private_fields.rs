// Family 4: External crates cannot construct an unauthenticated ChunkKindAdjacencySummary.
use worth_relational_storage::internal_port::storage::residency::chunked::chunk_summary::ChunkKindAdjacencySummary;

pub fn forge_unauthenticated_chunk_summary() {
    let _summary = ChunkKindAdjacencySummary {
        record_kinds: Vec::new(),
        adjacency_kinds: Vec::new(),
    };
}

fn main() {}
