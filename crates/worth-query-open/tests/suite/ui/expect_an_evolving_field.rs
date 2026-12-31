use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthBinaryValue,
    WorthEntity,
};
use worth_query_host::{Draft, Error};
use worth_query_ops::OpsDraftAdvancedExt;

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "expect.reading", version = 2)]
pub struct Reading {
    pub celsius: i32,
    #[worth(since = 2)]
    pub humidity: u8,
}

#[derive(WorthEntity)]
#[worth(name = "expect.row")]
pub struct Row {
    pub rank: i64,
    pub reading: Option<Reading>,
}

#[derive(WorthAction)]
#[worth(name = "expect.change", writes(Row::RANK))]
pub struct Change {}

worth_program! {
    pub struct Records;
    name: "expect.records",
    entities: [Row],
    actions: [Change],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

// A stored earlier layout never equals the bytes of the value it reads as.
pub fn guard(draft: &mut Draft<'_, Records, Change>, row: EntityRef<Row>) -> Result<(), Error> {
    draft.expect_field(row, Row::READING, None)?;
    Ok(())
}

fn main() {
    let _: fn(&mut Draft<'_, Records, Change>, EntityRef<Row>) -> Result<(), Error> = guard;
}
