//! Approval cases and `Session::plan_action` reject an `EntityRef` of the
//! wrong subject entity at compile time.

use std::num::NonZeroU8;
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityRef, QuorumExpr, RebacPolicy, WorthAction,
    WorthApprovalCase, WorthEntity,
};
use worth_query_host::{HomeBuilder, Session};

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
#[worth(name = "ap.case_row")]
pub struct CaseRow {
    pub value: i64,
}

#[derive(WorthApprovalCase)]
#[worth(name = "ap.close_case", subject = Book, reads(Book::CODE), output = CaseRow)]
pub struct CloseCase;

const ONE: QuorumExpr = QuorumExpr::AtLeast {
    count: NonZeroU8::MIN,
    ability: Ability::Approve,
    distinct_from_authors: true,
};

#[derive(WorthAction)]
#[worth(name = "ap.close", writes(Book), quorum = ONE, approves = CloseCase)]
pub struct Close;

worth_program! {
    pub struct Ap;
    name: "ap",
    declare: [Book, Other, CaseRow, Close],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn wrong_subject(
    builder: HomeBuilder<Ap>,
    session: &Session<Ap>,
    other: EntityRef<Other>,
) {
    let _ = session.plan_action(other, Close);
    let _ = builder.approval_case::<Close>(|reads, _subject: EntityRef<Other>, _| {
        Ok(reads.case(CaseRow { value: 1 }))
    });
}

fn main() {}
