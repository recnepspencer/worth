// Family 4: Real HistoricalCursor forbids unbounded read_all_to_vec materialization.
use worth_runtime_world::facade::HistoricalBasisRow;
use worth_store_application::HistoricalCursor;

pub fn unbounded_cursor_materialization(
    mut cursor: HistoricalCursor<'_, HistoricalBasisRow>,
) -> Vec<HistoricalBasisRow> {
    cursor.read_all_to_vec()
}

fn main() {}
