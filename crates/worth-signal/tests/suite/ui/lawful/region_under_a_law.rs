use worth_id::Stamp;
use worth_ptree::{HeapNodeStore, RegionLaw};
use worth_signal::{Graph, Signal, SourceId};

/// Every row in one bucket.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Buckets;

impl RegionLaw for Buckets {
    type Place = u64;
    type Region = u64;
    type Image = u64;
    type Cover = (u64, u64);

    fn place(region: &u64) -> u64 {
        *region
    }
    fn cover(region: &u64) -> (u64, u64) {
        (*region, *region)
    }
    fn join(a: &(u64, u64), b: &(u64, u64)) -> (u64, u64) {
        (a.0.min(b.0), a.1.max(b.1))
    }
    fn may_enter(image: &u64, cover: &(u64, u64)) -> bool {
        cover.0 <= *image && *image <= cover.1
    }
    fn holds(image: &u64, region: &u64) -> bool {
        image == region
    }
    fn crosses(before: Option<&u64>, after: Option<&u64>, region: &u64) -> bool {
        (before == Some(region)) != (after == Some(region))
    }
}

fn declare(graph: &mut Graph<u64, i64, Stamp, HeapNodeStore, Buckets>, source: SourceId) {
    let reader = Signal::derive(move |reads| {
        reads.region(source, 7)?;
        Ok(0)
    });
    let _ = graph.add(reader);
}

fn main() {
    let _ = declare;
}
