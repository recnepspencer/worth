use worth_query_decl::{PersistentNameId, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "pick.datum")]
struct Datum {
    #[worth(named(standing = state))]
    target: PersistentNameId,
    state: u64,
}

fn main() {}
