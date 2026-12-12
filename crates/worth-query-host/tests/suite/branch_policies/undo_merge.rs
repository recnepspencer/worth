//! An undo of a raise is a price cut. The ordinary manual field and
//! independent review rules must both apply to this new plan.
use super::*;
use worth_query_host::{CommitId, MergePlanDigest};

fn raised() -> (
    Home<Shop>,
    Session<Shop>,
    Session<Shop>,
    EntityRef<Item>,
    CommitId,
) {
    let home = home();
    let pricing = [STOCKER, &[ShopAbility::Pricing.ability()]].concat();
    let ops = member(&home, "ops", &pricing, STOCKER);
    let qa = member(
        &home,
        "qa",
        &[Ability::Read],
        &[Ability::Approve, Ability::Read],
    );
    let item = stock(&ops, "deployment", 10).unwrap();
    let source = feature(&ops, |s| reprice(s, item, 11));
    let choices = Resolutions::new();
    let plan = ops
        .branches()
        .preview_merge(source, &choices)
        .unwrap()
        .digest();
    qa.branches()
        .approve_plan((MAIN, source), &choices, plan)
        .unwrap();
    let merged = ops
        .branches()
        .merge_branch(source, &choices, Some(plan), None)
        .unwrap()
        .commit()
        .unwrap();
    (home, ops, qa, item, merged)
}

fn reviewed(
    ops: &Session<Shop>,
    qa: &Session<Shop>,
    merged: CommitId,
) -> (BranchId, Resolutions, MergePlanDigest) {
    let b = ops.branches();
    let proposal = b.prepare_undo_merge(merged, "rollback").unwrap();
    let mut choices = Resolutions::new();
    let review = b.preview_merge(proposal, &choices).unwrap();
    assert_eq!(review.conflicts().len(), 1);
    let mut skip = Resolutions::new();
    skip.choose(&review.conflicts()[0], Side::Target);
    assert!(b.preview_merge(proposal, &skip).is_err());
    assert!(b
        .save_merge_review_choices(proposal, &skip, review.digest())
        .is_err());
    assert!(qa
        .branches()
        .approve_plan((MAIN, proposal), &skip, review.digest())
        .is_err());
    choices.choose(&review.conflicts()[0], Side::Source);
    let resolved = b.preview_merge(proposal, &choices).unwrap();
    assert!(resolved.conflicts().is_empty());
    let digest = resolved.digest();
    assert_ne!(digest, review.digest());
    assert!(matches!(
        b.undo_merge(merged, proposal, &choices, digest),
        Err(Error::Authz(_))
    ));
    qa.branches()
        .approve_plan((MAIN, proposal), &choices, digest)
        .unwrap();
    (proposal, choices, digest)
}

#[test]
fn a_manual_revert_requires_its_own_resolution_and_approval() {
    let (_home, ops, qa, item, merged) = raised();
    let (proposal, choices, digest) = reviewed(&ops, &qa, merged);
    let b = ops.branches();
    b.save_merge_review_choices(proposal, &choices, digest)
        .unwrap();
    assert_eq!(
        b.resume_merge_review(proposal).unwrap(),
        Some((choices.clone(), digest))
    );
    assert!(matches!(
        b.undo_merge(merged, proposal, &Resolutions::new(), digest),
        Err(Error::ReviewChanged)
    ));
    let receipt = b.undo_merge(merged, proposal, &choices, digest).unwrap();
    assert_eq!(ops.pin().unwrap().row(item).unwrap().price, 10);
    assert_eq!(newest_approvers(&ops), vec![DisclosedField::Withheld]);
    let retry = b.undo_merge(merged, proposal, &choices, digest).unwrap();
    assert!(!retry.changed());
    assert_eq!(retry.commit(), receipt.commit());
}

#[test]
fn moving_the_target_invalidates_a_fully_approved_rollback() {
    let (_home, ops, qa, item, merged) = raised();
    let (proposal, choices, digest) = reviewed(&ops, &qa, merged);
    let other = stock(&ops, "independent", 42).unwrap();
    let result = ops
        .branches()
        .undo_merge(merged, proposal, &choices, digest);
    assert!(matches!(result, Err(Error::ReviewChanged)), "{result:?}");
    let pin = ops.pin().unwrap();
    assert_eq!(pin.row(item).unwrap().price, 11);
    assert_eq!(pin.row(other).unwrap().price, 42);
}

#[test]
fn revoking_the_approver_before_publication_withholds_the_rollback() {
    let (home, ops, qa, item, merged) = raised();
    let (proposal, choices, digest) = reviewed(&ops, &qa, merged);
    home.governance()
        .deactivate_principal(qa.principal())
        .unwrap();
    let result = ops
        .branches()
        .undo_merge(merged, proposal, &choices, digest);
    assert!(matches!(result, Err(Error::Authz(_))), "{result:?}");
    assert_eq!(ops.pin().unwrap().row(item).unwrap().price, 11);
}
