use worth_query_decl::{WorthEntity};
use worth_query_decl::lowering::{PersistentNameId, WorthEntity};

type Saved = PersistentNameId;

#[derive(WorthEntity)]
#[worth(name = "pick.datum")]
struct Datum {
    target: Saved,
}

fn main() {}
