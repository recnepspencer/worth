#[path = "../compile_fences/declared.rs"]
mod declared;
use declared::*;
use worth_query_decl::EntityRef;
use worth_query_host::{EntityName, NameSelection};
use worth_query_open::ProducerReads;

/// Reading a named row does not grant its names.
fn wrong(reads: &mut ProducerReads<'_, Position>, task: EntityRef<Task>, name: EntityName) {
    let _ = reads.name_of::<Names>(task.id());
    let _ = reads.resolve_name::<Names>(name, NameSelection::Exact);
}

fn main() {}
