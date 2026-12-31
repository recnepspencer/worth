#[path = "../compile_fences/declared.rs"]
mod declared;
use declared::*;
use worth_query_decl::EntityRef;
use worth_query_open::ProducerReads;

/// `Cost` is registered in the program, but `Position` does not use it.
fn wrong(reads: &mut ProducerReads<'_, Position>, task: EntityRef<Task>) {
    let _ = reads.output::<Cost>(task);
}

fn main() {}
