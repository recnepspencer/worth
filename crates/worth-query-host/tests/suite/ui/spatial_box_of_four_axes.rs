use worth_query_decl::{SpatialBox, WorthProducer, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "bank.lot")]
pub struct Lot { pub area: SpatialBox<4> }

#[derive(WorthProducer)]
#[worth(producer = "bank.price", evaluation = fresh, output = u64, reads(Lot::AREA), memo(Lot::AREA))]
pub struct Price;

fn main() {}
