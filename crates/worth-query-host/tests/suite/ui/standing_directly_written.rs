use worth_query_decl::{worth_program, BranchAuthorization, EntityRef, NameStanding, NamedRef, RebacPolicy, WorthAction, WorthEntity};
use worth_query_decl::lowering::{WorthAction, WorthEntity};
use worth_query_host::{Draft, Error};
#[derive(Clone, Copy, Eq, PartialEq, worth_query_decl::WorthNameRole)]
#[worth(name = "plan.roles")]
pub enum Role { Main = 1 }
#[derive(worth_query_decl::WorthNamingScheme)]
#[worth(name = "plan.names", entity = Model, role = Role)]
pub struct Names;


#[derive(WorthEntity)]
#[worth(name = "pick.model")]
pub struct Model {
    pub revision: u64,
}

#[derive(WorthEntity)]
#[worth(name = "pick.datum", disclosed_with = Model)]
pub struct Datum {
    pub model: EntityRef<Model>,
    #[worth(on_broken = ask, standing = state)]
    pub target: NamedRef<Names>,
    pub state: NameStanding,
}

#[derive(WorthAction)]
#[worth(name = "pick.edit", writes(Datum))]
pub struct Edit {}

worth_program! {
    pub struct Picks;
    name: "pick",  
    
    declare: [Model, Datum, Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn force(draft: &mut Draft<'_, Picks, Edit>, id: EntityRef<Datum>) -> Result<(), Error> {
    draft.set(id, Datum::STATE, NameStanding::Live)
}

fn main() {}
