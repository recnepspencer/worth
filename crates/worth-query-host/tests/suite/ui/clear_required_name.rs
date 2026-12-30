#[path = "../compile_fences/names.rs"]
mod names;
use names::*;
use worth_query_decl::*;

#[derive(WorthSchema)]
#[worth(entity = "pick.datum")]
pub struct Datum {
    #[worth(on_broken = clear, standing = state)]
    pub pick: NamedRef<Names>,
    pub state: NameStanding,
}

fn main() {}
