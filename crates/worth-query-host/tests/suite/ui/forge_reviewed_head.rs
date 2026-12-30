use worth_query_host::{BranchHead, HeadWire, ReviewedHead};

fn forge(wire: HeadWire, seen: ReviewedHead) -> ReviewedHead {
    ReviewedHead { position: BranchHead::from_wire(wire), ..seen }
}

fn main() {}
