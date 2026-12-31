use worth_query_decl::{WorthEntity};
use worth_query_decl::lowering::{PersistentNameId, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "pick.datum")]
struct Datum {
    #[worth(on_broken = ask)]
    target: PersistentNameId,
}

fn main() {}
