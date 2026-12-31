#[path = "../compile_fences/declared.rs"]
mod declared;
use declared::*;
use worth_query_host::ChargedBytes;
use worth_query_open::ProducerReads;

/// Arithmetic is charged to the lent work, never to the reader.
fn charges(reads: &mut ProducerReads<'_, Cost>) {
    let _ = reads.charge(1);
    let _ = reads.charge(1, ChargedBytes::ZERO);
}

fn main() {}
