use worth_query_decl::{WorthBinaryValue, WorthQuery, WorthEntity};
use worth_query_decl::lowering::{WorthQuery, WorthEntity};
use worth_query_host::{GroupBy, Live};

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
pub fn by_reading(live: Live<(), Rows>) -> GroupBy<(), Rows, Option<Reading>> {
    live.group_by(Row::READING)
}

fn main() {
    let _: fn(Live<(), Rows>) -> GroupBy<(), Rows, Option<Reading>> = by_reading;
}
