use worth_query_decl::{WorthComponents, WorthEntity};
use worth_query_decl::lowering::{WorthComponents, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "stock.depot")]
struct Depot { code: u64 }

#[derive(WorthEntity)]
#[worth(name = "stock.bin")]
struct Bin { code: u64 }

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "stock.lane", from = Bin, to = Bin, same_partition)]
struct Lane;

#[derive(WorthComponents)]
#[worth(name = "stock.zone", of = Bin, joined_by(Lane))]
struct Zone;

fn main() {}
