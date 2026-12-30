use worth_query_decl::{EntityRef, WorthComponents, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "stock.depot")]
struct Depot { code: u64 }

#[derive(WorthSchema)]
#[worth(entity = "stock.bin", disclosed_with = Depot)]
struct Bin { depot: EntityRef<Depot> }

#[derive(WorthSchema)]
#[worth(relation = "stock.lane", from = Bin, to = Depot, same_partition)]
struct Lane;

#[derive(WorthComponents)]
#[worth(components = "stock.zone", of = Bin, joined_by(Lane))]
struct Zone;

fn main() {}
