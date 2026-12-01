//! Who may merge, and that a merge is authorized when it is decided.
use worth_query_host::facade::branches::{BranchAbility, BranchDenial, MergeOutcome, RefSpec};

use super::branch_catalog_court::{approved, cut, named};
use super::forked_home::{on_each_medium, ForkedHome};
use super::*;

/// What `subject` is answered of merging `draft` into the serving branch, of
/// previewing that and of a diff.
fn answers(world: &ForkedHome, subject: &str, draft: &str) -> [Result<(), BranchDenial>; 3] {
    let admin = world.session("admin");
    let root = admin.branch();
    let at = admin.branches().observe(root).unwrap().revision();
    let from = RefSpec::Branch(named(draft));
    let draft = admin.branches().resolve_ref(&from).unwrap();
    let session = world.session(subject);
    let branches = session.branches();
    let answers = [
        branches
            .merge(root, at, draft.branch(), draft.revision())
            .map(drop),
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
        let at = hugo.branches().observe(root).unwrap().revision();
        let at_draft = hugo.branches().observe(draft.branch()).unwrap().revision();
        assert!(matches!(
            hugo.branches().merge(root, at, draft.branch(), at_draft),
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
        assert!(
            matches!(
                merged,
                Err(BranchDenial::AbilityDenied(BranchAbility::Merge))
            ),
            "hugo may not merge: {merged:?}"
        );
        assert!(
            previewed.is_ok() && compared.is_ok(),
            "hugo reviews what hugo may not merge: {previewed:?} {compared:?}"
        );
        assert!(!approved(&world.session("carol"), "D1"));
    });
}
