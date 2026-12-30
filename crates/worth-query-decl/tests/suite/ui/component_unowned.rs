use worth_query_decl::{WorthComponents, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "stock.depot")]
struct Depot { code: u64 }

#[derive(WorthSchema)]
#[worth(entity = "stock.bin")]
struct Bin { code: u64 }

#[derive(WorthSchema)]
#[worth(relation = "stock.lane", from = Bin, to = Bin, same_partition)]
struct Lane;

#[derive(WorthComponents)]
#[worth(components = "stock.zone", of = Bin, joined_by(Lane))]
struct Zone;

fn main() {}
