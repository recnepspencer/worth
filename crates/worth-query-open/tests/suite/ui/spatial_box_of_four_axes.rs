use worth_query_decl::{SpatialBox, WorthEntity};
use worth_query_decl::lowering::{WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "bank.lot")]
pub struct Lot { pub area: SpatialBox<4> }

#[worth_query_decl::question(name = "bank.price", question = worth_query_decl::EntityRef<Lot>, output = u64, memo(Lot::AREA))]
pub struct Price;

fn main() {}
