#[path = "../compile_fences/names.rs"]
mod names;
use names::*;
use worth_query_decl::*;

#[derive(WorthSchema)]
#[worth(entity = "pick.datum")]
pub struct Datum {
    pub part: EntityRef<Part>,
    #[worth(within = part, on_broken = ask, standing = state)]
    pub pick: NamedRef<Names>,
    pub state: NameStanding,
}

fn main() {}
