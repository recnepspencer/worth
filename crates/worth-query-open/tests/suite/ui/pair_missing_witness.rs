use worth_query_decl::{EntityRef, WorthEntity, WorthSettledRow};
use worth_query_decl::lowering::{WorthEntity, WorthSettledRow};

#[derive(WorthEntity)]
#[worth(name = "fence.part")]
pub struct Part {
    pub size: u64,
}

/// Whoever saw this row would learn of a part it may not see.
#[derive(WorthSettledRow)]
#[worth(name = "fence.pair", key(left, right), witnessed_by(left))]
pub struct Pair {
    pub left: EntityRef<Part>,
    pub right: EntityRef<Part>,
    pub gap: u64,
}

fn main() {}
