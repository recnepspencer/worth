use worth_query_decl::{worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthEntity};
use worth_query_decl::lowering::{WorthAction, WorthEntity};
use worth_query_host::{EditStage, EditView};

#[derive(WorthEntity)]
#[worth(name = "edit.row")]
pub struct Row {
    pub rank: i64,
    pub total: i64,
}

#[derive(WorthAction)]
#[worth(name = "edit.change", writes(Row::RANK))]
pub struct Change {}

worth_program! {
    pub struct Records;
    name: "edit.records",

    
    declare: [Row, Change],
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
