use pick_parts::*;
use worth_query_decl::*;
use worth_query_decl::lowering::*;

#[derive(WorthEntity)]
#[worth(name = "pick.datum")]
pub struct Datum {
    #[worth(link = Uses)]
    pub part: Option<EntityRef<Part>>,
    #[worth(within = part, on_broken = ask, standing = state)]
    pub pick: NamedRef<Names>,
    pub state: NameStanding,
}
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "pick.uses", from = Datum, to = Part, max_out = 1)]
pub struct Uses;

fn main() {}
