//! Typed record keys refuse wrong key types on `Draft::record`,
//! `Session::record`, and `GovernanceTx::record` at compile time.

use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, WorthAction, WorthEntity, WorthRecord,
};
use worth_query_host::{Draft, GovernanceTx, Session};
use worth_query_ops::OpsSessionExt;

#[derive(WorthEntity)]
#[worth(name = "rec.book")]
pub struct Book {
    pub code: i64,
}

#[derive(WorthRecord)]
#[worth(name = "rec.slot", key(slot))]
pub struct Slot {
    pub slot: u64,
    pub value: i64,
}

#[derive(WorthAction)]
#[worth(name = "rec.edit", reads(Slot), writes(Book))]
pub struct Edit;

worth_program! {
    pub struct Recs;
    name: "rec",
    declare: [Book, Slot, Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn wrong_keys(draft: &mut Draft<'_, Recs, Edit>, session: &Session<Recs>, gov: &mut GovernanceTx<'_, Recs>) {
    let _ = draft.record::<Slot>(&"not-a-u64");
    let _ = session.record::<Slot>(&"not-a-u64");
    let _ = gov.record::<Slot>(&"not-a-u64");
}

fn main() {}
