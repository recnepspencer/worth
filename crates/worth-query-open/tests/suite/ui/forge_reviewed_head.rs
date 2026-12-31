use worth_query_host::{BranchHead, ReviewedHead};
use worth_query_ops::HeadWire;

fn forge(wire: HeadWire, seen: ReviewedHead) -> ReviewedHead {
    ReviewedHead { position: BranchHead::from_wire(wire), ..seen }
}

fn main() {}
