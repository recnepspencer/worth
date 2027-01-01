use worth_query_decl::{WorthBinaryValue, WorthQuery, WorthEntity};
use worth_query_host::{LivePage, LiveGroup};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthBinaryValue)]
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

// One value stored in two layouts would fall in two buckets.
pub fn by_reading(live: LivePage<(), Rows>) -> LiveGroup<(), Rows, Option<Reading>> {
    live.grouped(Row::READING, Row::RANK)
}

fn main() {
    let _: fn(LivePage<(), Rows>) -> LiveGroup<(), Rows, Option<Reading>> = by_reading;
}
