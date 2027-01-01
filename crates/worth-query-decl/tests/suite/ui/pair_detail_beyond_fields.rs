use worth_query_decl::*;
use worth_query_decl::lowering::*;

#[derive(WorthEntity)]
#[worth(name = "floor.part")]
pub struct Part {
    pub zone: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

#[derive(WorthIndex)]
#[worth(name = "floor.zones", on = Part, ordered(zone))]
pub struct Zones;

#[derive(WorthSettledRow)]
#[worth(name = "floor.near", key(left, right), witnessed_by(left, right))]
pub struct Near {
    pub left: EntityRef<Part>,
    pub right: EntityRef<Part>,
    pub gap: i64,
    #[worth(sensitive)]
    pub price: Detailed<i64, NoRefusal>,
}

#[worth_query_decl::settle_inputs(reads(Part::COST), probes(Zones))]
pub struct Pricing;

#[derive(WorthPairProducer)]
#[worth(name = "floor.find", left = Zones, right = Zones, row = Near, detail = Pricing)]
pub struct Find;

fn main() {}
