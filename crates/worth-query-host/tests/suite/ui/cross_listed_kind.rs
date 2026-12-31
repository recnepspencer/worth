//! `Note` is listed only among the actions. It also implements
//! `WorthEntity` by hand, standing in for `Posted`, but a listing as an
//! action declares no entity, so no entity operation accepts it.
use worth_query_decl::{
    worth_program, BranchAuthorization, DisclosedField, EntityDecl, EntityRef, Error, Openness,
    RebacPolicy, WorthAction, WorthEntity, WorthSchema,
};
use worth_query_host::PinnedSnapshot;

#[derive(WorthSchema)]
#[worth(entity = "fence.posted")]
pub struct Posted {
    pub code: i64,
}

#[derive(WorthAction)]
#[worth(action = "fence.note", writes(Posted))]
pub struct Note {
    pub code: i64,
}

impl WorthEntity for Note {
    type Profile = worth_query_decl::Ordinary;
    type Origin = worth_query_decl::Authored;
    const ENTITY: EntityDecl = Posted::ENTITY;
    type View = <Posted as WorthEntity>::View;
    fn view(slots: &[Option<DisclosedField>]) -> Result<Self::View, Error> {
        Posted::view(slots)
    }
    type Openness = Openness<true>;
}

worth_program! {
    pub struct Board;
    name: "fence.board",
    entities: [Posted],
    actions: [Note],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn listed(snapshot: &PinnedSnapshot<Board>, id: EntityRef<Posted>) {
    let _ = snapshot.view::<Posted>(id);
}

fn forged(snapshot: &PinnedSnapshot<Board>, id: EntityRef<Note>) {
    let _ = snapshot.view::<Note>(id);
}

fn main() {}

use worth_query_host::SnapshotRead;
