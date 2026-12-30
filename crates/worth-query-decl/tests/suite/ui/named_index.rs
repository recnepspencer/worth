use worth_query_decl::{NameStanding, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "pick.datum")]
struct Datum {
    #[worth(on_broken = ask, standing = state)]
    target: u64,
    state: NameStanding,
}

fn main() {}
