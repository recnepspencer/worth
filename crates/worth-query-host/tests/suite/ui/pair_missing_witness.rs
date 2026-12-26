use worth_query_decl::{EntityRef, WorthSchema, WorthSettledRow};

#[derive(WorthSchema)]
#[worth(entity = "fence.part")]
pub struct Part {
    pub size: u64,
}

/// Whoever saw this row would learn of a part it may not see.
#[derive(WorthSettledRow)]
#[worth(settled = "fence.pair", key(left, right), witnessed_by(left))]
pub struct Pair {
    pub left: EntityRef<Part>,
    pub right: EntityRef<Part>,
    pub gap: u64,
}

fn main() {}
