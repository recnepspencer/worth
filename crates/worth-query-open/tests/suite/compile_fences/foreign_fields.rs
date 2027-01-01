//! The row lives in pick-parts, so rustc cannot assume its associated
//! marker projections are distinct when checking these implementations.
use pick_parts::Definition;
use worth_query_decl::{
    entity, relation, settle_inputs, view, worth_program, BranchAuthorization, EntityRef,
    RebacPolicy, WorthProducer,
};
use worth_query_host::{action, settle, Draft, Error};
use worth_query_open::{ProducerReads, Unproduced};

#[entity(name = "catalog.occurrence")]
pub struct Occurrence {
    pub label: u64,
}

#[relation(name = "catalog.instantiates", from = Occurrence, to = Definition, max_out = 1)]
pub struct Instantiates;

#[derive(WorthProducer)]
#[worth(name = "catalog.grouped", subject = Definition, reads(Definition::{ADDRESS, KIND}), output = u32)]
pub struct Grouped;

#[derive(WorthProducer)]
#[worth(name = "catalog.split", subject = Definition, reads(Definition::ADDRESS), reads(Definition::KIND), output = u32)]
pub struct Split;

#[settle_inputs(reads(Definition::{ADDRESS, KIND}), reads_earlier(Definition::{ADDRESS, KIND}), departing(Definition::{ADDRESS, KIND}))]
pub struct History;

#[settle(name = "catalog.direct", reads(Definition::{ADDRESS, KIND}))]
pub fn direct(
    reads: &mut ProducerReads<'_, Direct>,
    id: EntityRef<Definition>,
) -> Result<u32, Unproduced> {
    Ok(reads.read_field(id, Definition::ADDRESS)? + reads.read_field(id, Definition::KIND)?)
}

#[settle(
    name = "catalog.linked",
    linked(Instantiates, Definition::ADDRESS),
    linked(Instantiates, Definition::KIND)
)]
pub fn linked(
    reads: &mut ProducerReads<'_, Linked>,
    id: EntityRef<Occurrence>,
) -> Result<bool, Unproduced> {
    Ok(
        reads.linked_field::<Instantiates, _, _>(id, Definition::ADDRESS)?
            == reads.linked_field::<Instantiates, _, _>(id, Definition::KIND)?,
    )
}

#[view(of = Definition)]
pub struct Summary {
    pub kind: u32,
    pub address: u32,
}

#[action(name = "catalog.adjust", writes(Definition::{ADDRESS, KIND}))]
pub fn adjust(
    draft: &mut Draft<'_, Catalog, Adjust>,
    id: EntityRef<Definition>,
) -> Result<(), Error> {
    draft.set(id, Definition::ADDRESS, 1)?;
    draft.set(id, Definition::KIND, 2)
}

worth_program! {
    pub struct Catalog;
    name: "catalog",
    declare: [Definition, Adjust],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}
