use worth_query_decl::{
    decode_admitted, worth_program, BranchAuthorization, DecodeBudget, EntityRef, RebacPolicy,
    WorthAction, WorthBinaryValue, WorthSchema,
};
use worth_query_host::{Draft, Error};

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(namespace = "expect.reading", version = 2)]
pub struct Reading {
    pub celsius: i32,
    #[worth(since = 2)]
    pub humidity: u8,
}

#[derive(WorthSchema)]
#[worth(entity = "expect.row")]
pub struct Row {
    pub rank: i64,
    pub reading: Option<Reading>,
}

#[derive(WorthAction)]
#[worth(action = "expect.change", writes(Row::RANK))]
pub struct Change {}

worth_program! {
    pub struct Records;
    name: "expect.records",
    entities: [Row],
    actions: [Change],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

// A field holding no evolving type is expected by value; the row holding
// an evolving one is expected by its stamp.
pub fn guard(draft: &mut Draft<'_, Records, Change>, row: EntityRef<Row>) -> Result<(), Error> {
    draft.expect_field(row, Row::RANK, Some(1))?;
    draft.expect_stamp(row, None)?;
    Ok(())
}

fn main() {
    let _: fn(&mut Draft<'_, Records, Change>, EntityRef<Row>) -> Result<(), Error> = guard;
    let _ = decode_admitted::<[u8; 1]>(&[], DecodeBudget::STORED);
}
