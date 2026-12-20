use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthSchema,
};
use worth_query_host::{Draft, ScopeKey};

#[derive(WorthSchema)]
#[worth(entity = "scope.row")]
pub struct Row {
    pub rank: i64,
}

#[derive(WorthAction)]
#[worth(action = "scope.change", writes(Row::RANK))]
pub struct Change {}

worth_program! {
    pub struct Records;
    name: "scope.records",
    entities: [Row],
    actions: [Change],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub fn relocate(draft: &mut Draft<'_, Records, Change>, row: EntityRef<Row>) {
    let _ = draft.move_scope(row, ScopeKey::named("private"));
}

fn main() {}
