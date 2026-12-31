use worth_query_decl::{WorthGroup, WorthEntity, EntityRef};

#[derive(WorthEntity)]
#[worth(name = "stock.depot")]
struct Depot { code: u64 }

#[derive(WorthEntity)]
#[worth(name = "stock.line", disclosed_with = Depot)]
struct Line {
    depot: EntityRef<Depot>,
    code: u64,
}

#[derive(WorthGroup)]
#[worth(name = "stock.wave", groups(Line by (Depot::CODE)))]
struct Wave;

fn main() {}
