//! Who may merge, and that a merge is authorized when it is decided.
use worth_query_host::facade::branches::{
    BranchAbility, BranchDenial, MergeOutcome, MergeReview, PreviewOutcome, RefSpec,
};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;

use super::branch_catalog_court::{approved, cut, named};
use super::forked_home::{on_each_medium, ForkedHome};
use super::*;

/// A merge of `draft` into the serving branch, as a reviewer who may only read
/// branches reviews it.
fn reviewed(world: &ForkedHome, draft: Branch) -> MergeReview {
    let reviewer = world.session("hugo");
    match reviewer.branches().preview_merge(reviewer.branch(), draft) {
        Ok(PreviewOutcome::Preview(preview)) => *preview.review().unwrap(),
        other => panic!("the preview decides: {other:?}"),
    }
}

/// What `subject` is answered of merging `draft` into the serving branch, of
/// previewing that and of a diff.
fn answers(world: &ForkedHome, subject: &str, draft: &str) -> [Result<(), BranchDenial>; 3] {
    let admin = world.session("admin");
    let root = admin.branch();
    let at = admin.branches().observe(root).unwrap().revision();
    let from = RefSpec::Branch(named(draft));
    let draft = admin.branches().resolve_ref(&from).unwrap();
    let review = reviewed(world, draft.branch());
    let session = world.session(subject);
    let branches = session.branches();
    let answers = [
        branches.merge(root, draft.branch(), &review).map(drop),
        branches.preview_merge(root, draft.branch()).map(drop),
        branches.diff(&from, &from).map(drop),
    ];
    let moved = admin.branches().observe(root).unwrap().revision();
    assert_eq!(moved, at, "nothing moved");
    answers
}

#[test]
fn a_merge_needs_the_merge_ability_and_the_ability_to_read_what_it_discloses() {
    on_each_medium("merge-authority", |world| {
        let draft = cut(&world, "draft");
        assert!(approves(
            &world.session("alice").on_branch(draft.branch()),
            "D1"
        ));
        for answer in answers(&world, "ines", "draft") {
            assert!(
                matches!(
                    answer,
                    Err(BranchDenial::AbilityDenied(BranchAbility::ReadBranches))
                ),
                "ines merges and may not read: {answer:?}"
            );
        }
        let hugo = world.session("hugo");
        let root = hugo.branch();
        let review = reviewed(&world, draft.branch());
        assert!(matches!(
            hugo.branches().merge(root, draft.branch(), &review),
            Ok(MergeOutcome::Merged { .. })
        ));
        assert!(approved(&world.session("carol"), "D1"));
    });
}

/// The serving branch is unprotected, so only the ability decides.
#[test]
fn a_revoked_merge_ability_still_reviews_and_merges_nothing_into_an_unprotected_branch() {
    on_each_medium("merge-revoked", |world| {
        let draft = cut(&world, "draft");
        assert!(approves(
            &world.session("alice").on_branch(draft.branch()),
            "D1"
        ));
        revoke(&world.session("admin"), "hugo-merges-site");
        let [merged, previewed, compared] = answers(&world, "hugo", "draft");
        // Without the merge ability a merge stands on the program's reach, and
        // hugo reads no site's documents.
        assert!(
            matches!(merged, Err(BranchDenial::RebacReachInsufficient)),
            "hugo may not merge: {merged:?}"
        );
        assert!(
            previewed.is_ok() && compared.is_ok(),
            "hugo reviews what hugo may not merge: {previewed:?} {compared:?}"
        );
        assert!(!approved(&world.session("carol"), "D1"));
    });
}
