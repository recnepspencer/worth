#[path = "../compile_fences/declared.rs"]
mod declared;
use declared::*;
use worth_query_decl::{EntityRef, WorthReads};
use worth_query_host::{OrderedProbe, ProducerReads};

#[derive(WorthReads)]
#[worth(probes_earlier(ByCost), reads(Task::COST))]
pub struct Prefix;

/// Reading a key's field, or probing its strict prefix, does not grant a
/// probe of the current rank.
fn wrong(reads: &mut ProducerReads<'_, Prefix>, board: EntityRef<Board>, probe: OrderedProbe<i64>) {
    let _ = reads.probe::<ByCost>(board, probe.clone());
    let _ = reads.probe_first::<ByCost>(board, probe);
}

fn main() {}
