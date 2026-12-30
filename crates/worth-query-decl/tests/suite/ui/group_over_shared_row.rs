use worth_query_decl::{WorthGroup, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "stock.depot")]
struct Depot { code: u64 }

#[derive(WorthSchema)]
#[worth(entity = "stock.line")]
struct Line {
    code: u64,
}

#[derive(WorthGroup)]
#[worth(group = "stock.wave", groups(Line by (Line::CODE)))]
struct Wave;

fn main() {}
