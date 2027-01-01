#[path = "../compile_fences/addresses.rs"]
mod addresses;
use addresses::*;

fn wrong(row: worth_query_open::Slot<Page>) {
    let _ = row.split_from(7_u64);
    let _ = row.merged_from([1_u64, 2_u64]);
    let _ = row.kept_from(7_u64);
}

fn main() {}
