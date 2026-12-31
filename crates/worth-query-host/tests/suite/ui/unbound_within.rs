use pick_parts::*;
use worth_query_decl::*;
use worth_query_decl::lowering::*;

#[derive(WorthEntity)]
#[worth(name = "pick.datum")]
pub struct Datum {
    pub part: EntityRef<Part>,
    #[worth(within = part, on_broken = ask, standing = state)]
    pub pick: NamedRef<Names>,
    pub state: NameStanding,
}

fn main() {}
