#[path = "../compile_fences/declared.rs"]
mod declared;
use declared::*;
use worth_query_decl::{EntityRef, WorthReads, IndexProbe};
use worth_query_host::EntityName;
use worth_query_open::{Departing, ProducerReads};

#[derive(WorthReads)]
#[worth(departing(Item::COST), probes(ByCost))]
pub struct Costs;

#[derive(WorthReads)]
#[worth(predecessor(Next))]
pub struct Before;

/// A name finds a row, so the row itself must be declared.
fn unread(reads: &mut ProducerReads<'_, Before>, task: EntityRef<Task>, name: EntityName) {
    let _ = reads.predecessor_named::<Next, Task>(task, name);
}

fn wrong(
    reads: &mut ProducerReads<'_, Costs>,
    row: &Departing<Item, Costs>,
    task: EntityRef<Task>,
    probe: &IndexProbe,
) {
    let _ = row.field(Item::BOARD);
    let _ = reads.predecessor::<Next, ByCost>(task, probe);
}

fn unlisted(reads: &mut ProducerReads<'_, Position>) {
    let _ = reads.departing::<Item>();
}

fn main() {}
