use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy, WorthAction, WorthProgram, WorthEntity, EntityId};
use worth_query_decl::lowering::{WorthAction, WorthEntity};
use worth_query_host::{ActionPlan, ApprovalDigest, ConflictReview, RefTransaction, Session, StagedPreview};
use worth_query_ops::{OpsRefTransactionExt, OpsSessionExt, SignedMergePlan, StagedSignedMerge};

#[derive(WorthEntity)]
#[worth(name="sign.entry")]
pub struct Entry { pub amount:i64 }
#[derive(WorthEntity)]
#[worth(name="sign.other")]
pub struct Other { pub amount:i64 }
#[derive(WorthAction)]
#[worth(name="sign.sign", writes(Entry))]
pub struct Sign {}
#[derive(WorthAction)]
#[worth(name="sign.extra", writes(Other))]
pub struct Extra {}
worth_program! {
    pub struct Program;
    name:"sign",

    declare: [Entry,Other, Sign],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}
fn undeclared(r: RefTransaction<'_,Program>, m:&ConflictReview<Program>, id:EntityId) {
    let _ = r.plan_signed_merge(m,[0;32], id, Extra{}, |_,_| Ok(()));
}
fn wrong_row(r: RefTransaction<'_,Program>, m:&ConflictReview<Program>, id:EntityId) {
    let _ = r.plan_signed_merge(m,[0;32], id, Sign{}, |d,_| d.insert(Other{amount:1}).map(drop));
}
fn direct(s:&Session<Program>, a:&ActionPlan<Sign>) {
    let _ = s.prepare_signed_merge(a,None,|_|Ok(()));
}
fn escape(s:&Session<Program>, p:&SignedMergePlan<Program,Sign>) {
    let _ = s.inspect_signed_merge(p,|_,view|Ok(view));
}
fn substitute(s:&Session<Program>, preview:StagedPreview<Program,()>, digest:ApprovalDigest) {
    let _ = s.publish_signed_merge(preview);
    let _ = s.publish_signed_merge(digest);
}
fn cross<P:WorthProgram,Q:WorthProgram>(s:&Session<P>, stage:StagedSignedMerge<Q>) {
    let _ = s.publish_signed_merge(stage);
}
fn twice<P:WorthProgram>(s:&Session<P>, stage:StagedSignedMerge<P>) {
    let _ = s.publish_signed_merge(stage);
    let _ = s.publish_signed_merge(stage);
}
fn main() {}
