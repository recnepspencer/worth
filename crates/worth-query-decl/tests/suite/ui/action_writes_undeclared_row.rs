use worth_query_decl::{BoundedString, WorthAction, WorthEntity};
use worth_query_decl::lowering::{WorthAction, WorthEntity, Writes};

#[derive(WorthEntity)]
#[worth(name = "fence.listed")]
pub struct Listed {
    pub name: BoundedString<8>,
}

#[derive(WorthEntity)]
#[worth(name = "fence.shelf")]
pub struct Shelf {
    pub name: BoundedString<8>,
}

#[derive(WorthAction)]
#[worth(name = "fence.stock", writes(Listed))]
pub struct Stock {}

/// What a write door asks of an action before it writes `E`.
fn writes<A: Writes<E>, E>() {}

fn main() {
    writes::<Stock, Listed>();
    writes::<Stock, Shelf>();
}
