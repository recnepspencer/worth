use worth_query_decl::{WorthGroup, WorthEntity};
use worth_query_decl::lowering::{WorthGroup, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "stock.depot")]
struct Depot { code: u64 }

#[derive(WorthEntity)]
#[worth(name = "stock.line")]
struct Line {
    code: u64,
}

#[derive(WorthGroup)]
#[worth(name = "stock.wave", groups(Line by (Line::CODE)))]
struct Wave;

fn main() {}
