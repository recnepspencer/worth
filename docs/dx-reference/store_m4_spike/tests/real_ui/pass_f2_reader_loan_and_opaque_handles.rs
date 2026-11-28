// Positive control (Family 2): non-escaping borrowed views & public opaque handle APIs compile.
use worth_relational_storage::internal_port::storage::residency::chunked::value_reader::ValueReader;
use worth_runtime_world::facade::{HistoricalBasisRow, HomeRootManifest, PinId};
use worth_store::pin_table::RootPinId;
use worth_store_application::{HistoricalCursor, RetainedBasisToken};
use worth_store_physical_format::ExtentAllocationGeneration;

pub fn lawful_non_escaping_borrows(
    cursor: HistoricalCursor<'_, HistoricalBasisRow>,
    mut reader: ValueReader<'_>,
    pin: PinId,
    root_pin: RootPinId,
    token: &RetainedBasisToken,
    manifest: &HomeRootManifest,
    generation: ExtentAllocationGeneration,
) -> (bool, usize, u64, u64, u64, u64) {
    let has_row = cursor.peek_borrowed_row().is_some();
    drop(cursor);
    let win_len = reader
        .next_window()
        .ok()
        .flatten()
        .map_or(0, <[u8]>::len);
    drop(reader);
    (
        has_row,
        win_len,
        pin.ordinal(),
        root_pin.ordinal(),
        u64::from(token.format_version()) + manifest.frontier_sequence(),
        generation.root_publication_generation(),
    )
}

fn main() {}
