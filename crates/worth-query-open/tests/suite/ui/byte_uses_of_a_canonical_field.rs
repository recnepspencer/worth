use worth_query_decl::{worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthBinaryValue, WorthQuery, WorthEntity};
use worth_query_decl::lowering::{decode_admitted, DecodeBudget, WorthAction, WorthQuery, WorthEntity};
use worth_query_host::{Draft, Error, LivePage, LiveGroup, Precondition};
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

#[derive(WorthQuery)]
#[worth(name = "expect.rows", from = Row, public, order_by(rank))]
pub struct Rows;

#[derive(WorthAction)]
#[worth(name = "expect.change", writes(Row::RANK))]
pub struct Change {}

worth_program! {
    pub struct Records;
    name: "expect.records",


    declare: [Row, Change],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

// A field holding no evolving type is expected by value; the row holding
// an evolving one is expected by its stamp.
pub fn guard(draft: &mut Draft<'_, Records, Change>, row: EntityRef<Row>) -> Result<(), Error> {
    draft.expect_field(row, Row::RANK, Some(1))?;
    draft.require(Precondition::Stamp { entity: row.id(), stamp: None })?;
    Ok(())
}

// A key holding no evolving type groups rows by value.
pub fn by_rank(live: LivePage<(), Rows>) -> LiveGroup<(), Rows, i64> {
    live.grouped(Row::RANK, Row::RANK)
}

fn main() {
    let _: fn(&mut Draft<'_, Records, Change>, EntityRef<Row>) -> Result<(), Error> = guard;
    let _: fn(LivePage<(), Rows>) -> LiveGroup<(), Rows, i64> = by_rank;
    let _ = decode_admitted::<[u8; 1]>(&[], DecodeBudget::STORED);
}
