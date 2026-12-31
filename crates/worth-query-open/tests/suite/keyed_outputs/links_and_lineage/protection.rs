//! Even an ancestor target must settle a merge commit under this policy.
use super::*;
use crate::suite::fixture::grant;
use worth_query_decl::lowering::{
    ApprovalRule, ApprovalTrigger, BranchPolicyDecl, WorthBranchPolicy,
};
use worth_query_decl::{Ability, QuorumExpr, WorthBranch};
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsConflictReviewExt;

pub struct Review;
impl ::worth_query_decl::__macro::WorthDeclaration for Review {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Review {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new(
        "shipping.review",
        &[],
        &[ApprovalRule::new(
            "shipping.signoff",
            ApprovalTrigger::Always,
            QuorumExpr::AtLeast {
                count: std::num::NonZeroU8::MIN,
                ability: Ability::Approve,
                distinct_from_authors: true,
            },
        )],
    );
}
#[derive(WorthBranch)]
#[worth(name="release", policy=Review,forbid_direct_writes)]
pub struct Release;

#[test]
fn an_approved_merge_carries_a_birth_followed_by_a_split() {
    let w = setup_empty();
    let approver = principal(&w.home, "checker", &[Ability::Read, Ability::Approve]);
    let release = w.s.branches().create("release").unwrap();
    grant(
        &w.home,
        ("signoff", approver),
        &[Ability::Read, Ability::Approve],
        GrantTarget::Branch(release),
    );
    grant(
        &w.home,
        ("merge", w.s.principal()),
        OWNER,
        GrantTarget::Branch(release),
    );
    w.mode(1).unwrap();
    let whole = packages(&w.s)[0];
    let parent = w.s.pin().unwrap().name_of(whole.id()).unwrap().unwrap();
    w.mode(2).unwrap();
    let split = packages(&w.s);
    w.s.branches().switch(release).unwrap();
    let review =
        w.s.branches()
            .review(worth_query_host::ReviewTarget::Merge(MAIN))
            .unwrap();
    assert!(!review.fast_forward());
    assert!(review.with_candidate(|_| Ok(())).is_ok());
    w.home
        .session(approver)
        .unwrap()
        .branches()
        .approve(review.proposal().unwrap())
        .unwrap();
    w.s.branches()
        .merge_branch(MAIN, Some(review.digest().unwrap()), None)
        .unwrap();
    assert_eq!(packages(&w.s), split);
    let now = w.s.pin().unwrap();
    for (index, id) in [1, 2].into_iter().zip(split) {
        assert_eq!(
            now.resolve_side::<Names, _>(parent, Role::Side, &Side { index })
                .unwrap(),
            ResolvedName::Exact(id.id())
        );
    }
}
