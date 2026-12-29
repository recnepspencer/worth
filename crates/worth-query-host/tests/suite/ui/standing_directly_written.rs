use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, NameStanding, PersistentNameId, RebacPolicy,
    WorthAction, WorthSchema,
};
use worth_query_host::{Draft, Error};

#[derive(WorthSchema)]
#[worth(entity = "pick.datum")]
pub struct Datum {
    #[worth(named(standing = state))]
    pub target: PersistentNameId,
    pub state: NameStanding,
}

#[derive(WorthAction)]
#[worth(action = "pick.edit", writes(Datum))]
pub struct Edit {}

worth_program! {
    pub struct Picks;
    name: "pick", entities: [Datum], actions: [Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn force(draft: &mut Draft<'_, Picks, Edit>, id: EntityRef<Datum>) -> Result<(), Error> {
    draft.set(id, Datum::STATE, NameStanding::Live)
}

fn main() {}
