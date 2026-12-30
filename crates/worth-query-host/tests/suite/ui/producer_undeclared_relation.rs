#[path = "../compile_fences/declared.rs"]
mod declared;
use declared::*;
use worth_query_decl::{EntityRef, WorthReads};
use worth_query_host::ProducerReads;

#[derive(WorthReads)]
#[worth(incoming(Next))]
pub struct Callers;

/// `incoming` grants one direction, and no other question about the edge.
fn wrong(reads: &mut ProducerReads<'_, Callers>, task: EntityRef<Task>) {
    let _ = reads.outgoing::<Next>(task);
    let _ = reads.reaches::<Chain>(task, task);
    let _ = reads.dispute_precedence::<Next>(task, task);
}

fn main() {}
