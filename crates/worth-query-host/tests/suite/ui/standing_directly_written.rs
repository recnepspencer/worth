use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, NameStanding, NamedRef, RebacPolicy,
    WorthAction, WorthSchema,
};
use worth_query_host::{Draft, Error};
#[derive(Clone, Copy, Eq, PartialEq, worth_query_decl::WorthNameRole)]
#[worth(namespace = "plan.roles")]
pub enum Role { Main = 1 }
#[derive(worth_query_decl::WorthNamingScheme)]
#[worth(scheme = "plan.names", entity = Model, role = Role)]
pub struct Names;


#[derive(WorthSchema)]
#[worth(entity = "pick.model")]
pub struct Model {
    pub revision: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "pick.datum", disclosed_with = Model)]
pub struct Datum {
    pub model: EntityRef<Model>,
    #[worth(on_broken = ask, standing = state)]
    pub target: NamedRef<Names>,
    pub state: NameStanding,
}

#[derive(WorthAction)]
#[worth(action = "pick.edit", writes(Datum))]
pub struct Edit {}

worth_program! {
    pub struct Picks;
    name: "pick", entities: [Model, Datum], actions: [Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn force(draft: &mut Draft<'_, Picks, Edit>, id: EntityRef<Datum>) -> Result<(), Error> {
    draft.set(id, Datum::STATE, NameStanding::Live)
}

fn main() {}
