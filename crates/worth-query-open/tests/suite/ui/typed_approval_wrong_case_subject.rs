//! A review read must take the action subject.

use std::num::NonZeroU8;
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityRef, QuorumExpr, RebacPolicy, WorthAction,
    WorthEntity,
};
#[derive(WorthEntity)]
#[worth(name = "ap.book")]
pub struct Book {
    pub code: i64,
}

#[derive(WorthEntity)]
#[worth(name = "ap.other")]
pub struct Other {
    pub code: i64,
}

#[derive(WorthEntity)]
#[worth(binary,name = "ap.case_row")]
pub struct CaseRow {
    pub value: i64,
}

#[worth_query_host::read(program=Ap,name="ap.close_case")]
pub fn close_case(_r:&worth_query_host::Reads,book:EntityRef<Other>)->worth_query_host::Answer<CaseRow>{
    let _ = book;
    Ok(CaseRow{value:1})
}

const ONE: QuorumExpr = QuorumExpr::AtLeast {
    count: NonZeroU8::MIN,
    ability: Ability::Approve,
    distinct_from_authors: true,
};

#[derive(WorthAction)]
#[worth(name = "ap.close", subject = book, writes(Book), quorum(ONE, reviewing=close_case))]
pub struct Close {
    pub book: EntityRef<Book>,
}

worth_program! {
    pub struct Ap;
    name: "ap",
    declare: [Book, Other, CaseRow, CloseCase, Close],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn main() {}
