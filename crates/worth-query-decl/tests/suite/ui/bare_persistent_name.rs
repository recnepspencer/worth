use worth_query_decl::{PersistentNameId, WorthSchema};

type Saved = PersistentNameId;

#[derive(WorthSchema)]
#[worth(entity = "pick.datum")]
struct Datum {
    target: Saved,
}

fn main() {}
