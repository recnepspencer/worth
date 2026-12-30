use worth_query_decl::*;

#[derive(WorthSchema)]
#[worth(entity = "floor.part")]
pub struct Part {
    pub zone: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

#[derive(WorthManagedIndex)]
#[worth(index = "floor.zones", on = Part, ordered(zone))]
pub struct Zones;

#[derive(WorthSettledRow)]
#[worth(settled = "floor.near", key(left, right), witnessed_by(left, right))]
pub struct Near {
    pub left: EntityRef<Part>,
    pub right: EntityRef<Part>,
    pub gap: i64,
    #[worth(sensitive)]
    pub price: Detailed<i64, NoRefusal>,
}

#[derive(WorthReads)]
#[worth(reads(Part::COST), probes(Zones))]
pub struct Pricing;

#[derive(WorthPairProducer)]
#[worth(pairs = "floor.find", left = Zones, right = Zones, row = Near, detail = Pricing)]
pub struct Find;

fn main() {}
