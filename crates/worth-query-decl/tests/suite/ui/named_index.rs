use worth_query_decl::{NameStanding, WorthEntity};
use worth_query_decl::lowering::{WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "pick.datum")]
struct Datum {
    #[worth(on_broken = ask, standing = state)]
    target: u64,
    state: NameStanding,
}

fn main() {}
