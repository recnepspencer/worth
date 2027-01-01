#[path = "../compile_fences/foreign_fields.rs"]
mod permissions;
use permissions::{Adjust, Catalog, Direct, Instantiates, Linked, Occurrence};
use pick_parts::Definition;
use worth_query_decl::EntityRef;
use worth_query_host::Draft;
use worth_query_open::ProducerReads;

fn wrong(
    reads: &mut ProducerReads<'_, Direct>,
    links: &mut ProducerReads<'_, Linked>,
    draft: &mut Draft<'_, Catalog, Adjust>,
    id: EntityRef<Definition>,
    occurrence: EntityRef<Occurrence>,
) {
    let _ = reads.read_field(id, Definition::REVISION);
    let _ = links.linked_field::<Instantiates, _, _>(occurrence, Definition::REVISION);
    let _ = draft.set(id, Definition::REVISION, 3);
}

fn main() {}
