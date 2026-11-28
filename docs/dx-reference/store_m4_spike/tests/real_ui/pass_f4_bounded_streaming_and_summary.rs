// Positive control (Family 4): bounded ValueReader, verified ChunkKindAdjacencySummary,
// and admitted query window pages compile cleanly via lawful public APIs.
use worth_relational_storage::internal_port::identity::data::KindId;
use worth_relational_storage::internal_port::storage::residency::chunked::chunk_summary::ChunkKindAdjacencySummary;
use worth_relational_storage::internal_port::storage::residency::chunked::summary_scan::{
    scan_chunks, ChunkScan, ScanPruning,
};
use worth_relational_storage::internal_port::storage::residency::chunked::value_reader::ValueReader;
use worth_store_application::AdmittedQueryWindowPage;

pub fn lawful_bounded_streaming_and_summary(
    reader: &ValueReader<'_>,
    summary: &ChunkKindAdjacencySummary,
    _page: &AdmittedQueryWindowPage<()>,
) -> (usize, u64, bool) {
    let _scan_fn = scan_chunks;
    let _ = (ChunkScan::HeadKind(KindId(1)), ScanPruning::Summaries);
    (
        reader.window_bytes(),
        reader.remaining(),
        summary.may_contain_kind(KindId(1)),
    )
}

fn main() {}
