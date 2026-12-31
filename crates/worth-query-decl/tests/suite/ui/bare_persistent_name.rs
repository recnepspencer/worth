use worth_query_decl::{PersistentNameId, WorthEntity};

type Saved = PersistentNameId;

#[derive(WorthEntity)]
#[worth(name = "pick.datum")]
struct Datum {
    target: Saved,
}

fn main() {}
