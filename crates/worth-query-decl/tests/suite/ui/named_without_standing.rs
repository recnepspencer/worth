use worth_query_decl::{PersistentNameId, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "pick.datum")]
struct Datum {
    #[worth(on_broken = ask)]
    target: PersistentNameId,
}

fn main() {}
