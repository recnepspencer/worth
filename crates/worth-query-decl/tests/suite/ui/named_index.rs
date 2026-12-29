use worth_query_decl::{NameStanding, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "pick.datum")]
struct Datum {
    #[worth(named(standing = state))]
    target: u64,
    state: NameStanding,
}

fn main() {}
