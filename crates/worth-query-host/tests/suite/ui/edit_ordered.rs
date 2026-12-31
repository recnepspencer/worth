use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthSchema,
};
use worth_query_host::{EditStage, EditView};

#[derive(WorthSchema)]
#[worth(entity = "edit.row")]
pub struct Row {
    pub rank: i64,
    pub total: i64,
}

#[derive(WorthAction)]
#[worth(action = "edit.change", writes(Row::RANK))]
pub struct Change {}

worth_program! {
    pub struct Records;
    name: "edit.records",
    entities: [Row],
    actions: [Change],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub fn edit(
    view: &mut EditView<'_, Records, Change>,
    stage: &mut EditStage<'_, Records, Change>,
    row: EntityRef<Row>,
) {
    let _ = view.read_field(row, Row::TOTAL);
    let _ = stage.set(row, Row::RANK, 1);
    let _ = view.set(row, Row::RANK, 1);
    let _ = stage.set(row, Row::TOTAL, 1);
    let _ = stage.insert(Row { rank: 1, total: 0 });
}

fn main() {}
