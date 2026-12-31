use worth_query_decl::{PersistentNameId, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "pick.datum")]
struct Datum {
    #[worth(on_broken = ask)]
    target: PersistentNameId,
}

fn main() {}
