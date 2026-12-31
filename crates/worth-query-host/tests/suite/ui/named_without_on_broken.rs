use pick_parts::*;
use worth_query_decl::*;

#[derive(WorthEntity)]
#[worth(name = "pick.datum")]
pub struct Datum {
    #[worth(standing = state)]
    pub pick: NamedRef<Names>,
    pub state: NameStanding,
}

fn main() {}
