use worth_query_decl::{WorthGroup, WorthEntity, EntityRef};

#[derive(WorthEntity)]
#[worth(name = "stock.depot")]
struct Depot { code: u64 }

#[derive(WorthEntity)]
#[worth(name = "stock.line", disclosed_with = Depot)]
struct Line {
    depot: EntityRef<Depot>,
    #[worth(sensitive)] code: u64,
}

#[derive(WorthGroup)]
#[worth(name = "stock.wave", groups(Line by (Line::CODE)))]
struct Wave;

fn main() {}
