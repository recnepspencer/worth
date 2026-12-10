use worth_query_decl::{BoundedString, WorthAction, WorthSchema, Writes};

#[derive(WorthSchema)]
#[worth(entity = "fence.listed")]
pub struct Listed {
    pub name: BoundedString<8>,
}

#[derive(WorthSchema)]
#[worth(entity = "fence.shelf")]
pub struct Shelf {
    pub name: BoundedString<8>,
}

#[derive(WorthAction)]
#[worth(action = "fence.stock", writes(Listed))]
pub struct Stock {}

/// What a write door asks of an action before it writes `E`.
fn writes<A: Writes<E>, E>() {}

fn main() {
    writes::<Stock, Listed>();
    writes::<Stock, Shelf>();
}
