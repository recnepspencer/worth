#[path = "../compile_fences/names.rs"]
mod names;
use names::*;
use worth_query_decl::*;

#[derive(WorthSchema)]
#[worth(entity = "pick.datum")]
pub struct Datum {
    #[worth(link = Uses)]
    pub part: Option<EntityRef<Part>>,
    #[worth(within = part, on_broken = ask, standing = state)]
    pub pick: NamedRef<Names>,
    pub state: NameStanding,
}
#[derive(WorthSchema)]
#[worth(relation = "pick.uses", from = Datum, to = Part, max_out = 1)]
pub struct Uses;

fn main() {}
