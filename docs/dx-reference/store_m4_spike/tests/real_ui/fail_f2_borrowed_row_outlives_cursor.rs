// Family 2: BorrowedHistoricalRow cannot outlive its HistoricalCursor (ReaderLoan lifetime fence).
use worth_runtime_world::facade::HistoricalBasisRow;
use worth_store_application::{BorrowedHistoricalRow, HistoricalCursor};

pub fn escape_borrowed_row<'a>(
    cursor: HistoricalCursor<'a, HistoricalBasisRow>,
) -> Option<BorrowedHistoricalRow<'a, HistoricalBasisRow>> {
    let borrowed = cursor.peek_borrowed_row();
    drop(cursor);
    borrowed
}

fn main() {}
