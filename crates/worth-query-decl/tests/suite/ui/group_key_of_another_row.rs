use worth_query_decl::{WorthGroup, WorthSchema, EntityRef};

#[derive(WorthSchema)]
#[worth(entity = "stock.depot")]
struct Depot { code: u64 }

#[derive(WorthSchema)]
#[worth(entity = "stock.line", disclosed_with = Depot)]
struct Line {
    depot: EntityRef<Depot>,
    code: u64,
}

#[derive(WorthGroup)]
#[worth(group = "stock.wave", groups(Line by (Depot::CODE)))]
struct Wave;

fn main() {}
