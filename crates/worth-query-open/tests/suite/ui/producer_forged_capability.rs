#[path = "../compile_fences/declared.rs"]
mod declared;
use declared::*;
use std::marker::PhantomData;
use worth_query_decl::{__macro::ReadAt, __macro::ReadSlot, lowering::ReadsField};
use worth_query_decl::lowering::{WorthReadSet};
use worth_query_open::ProducerReads;

/// The capability itself has no implementation outside its declaration.
impl ReadsField<Task, <Task as worth_query_decl::lowering::GroupField<2>>::Marker> for Position {}

/// A claimed position must hold the claimed permission.
impl ReadAt<ReadSlot<Task, 0, TaskFieldRULE>> for Position {
    type At = <Position as ReadAt<ReadSlot<Task, 0, TaskFieldPOSITION>>>::At;
}

fn proven<C: ReadsField<Task, F>, F>() {}

/// The reader is made only by an evaluation.
fn made() -> ProducerReads<'static, Claims> {
    ProducerReads { set: PhantomData }
}

fn widened(reads: ProducerReads<'_, Position>) -> ProducerReads<'_, Claims> {
    ProducerReads { set: PhantomData, ..reads }
}

fn main() {
    let _ = Position::READS;
    proven::<Position, TaskFieldPOSITION>();
    proven::<Position, TaskFieldRULE>();
}
