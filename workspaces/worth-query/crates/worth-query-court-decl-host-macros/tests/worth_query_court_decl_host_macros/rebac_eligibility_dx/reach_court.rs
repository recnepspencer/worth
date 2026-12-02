//! S19 and M14: a principal's relationship-based reach over branches.
//!
//! A site reader is shown, of a scoped diff or preview, only the documents it
//! reaches, so two worlds that differ only in another site's documents answer it
//! alike. A principal without the merge ability lands a merge, an approval or a
//! promotion only where it reaches every record the source touched.
use worth_query_host::facade::branches::{
    BranchDenial, BranchRequestKey, MergeOutcome, MergeReview, PreviewOutcome, PromotionFate,
    ProposeOutcome, RefSpec,
};
use worth_query_host::facade::forks::ForkSpec;
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;

use super::branch_catalog_court::{approved, cut, named};
use super::forked_home::{on_each_medium, pair_on_each_medium, ForkedHome};
use super::program::{documents, OTHER_SITE};
use super::*;

/// The other site's administrator publishes `document` there, on `branch`.
fn publish_elsewhere(world: &ForkedHome, branch: Branch, document: &str) {
    world
        .session("admin2")
        .on_branch(branch)
        .run(roles::PublishDocument {
            site: OTHER_SITE.to_owned(),
            document: document.to_owned(),
        })
        .expect("the other site's administrator publishes there");
}

/// Everything carol, who reads her site's documents and may not read branches,
/// is answered of the draft and the serving branch, both ways round.
fn shown_to_carol(world: &ForkedHome) -> String {
    let carol = world.session("carol");
    let branches = carol.branches();
    let (main, draft) = (RefSpec::Head(carol.branch()), RefSpec::Branch(named("eco")));
    let scope = documents();
    let mut written = String::new();
    for (from, to) in [(&main, &draft), (&draft, &main), (&draft, &draft)] {
        let diff = branches.diff_within(&scope, from, to);
        let preview = branches.preview_merge_within(&scope, from, to);
        written.push_str(&format!("{diff:?}\n{preview:?}\n"));
    }
    written
}

#[test]
fn a_reader_is_shown_alike_two_worlds_that_differ_only_in_documents_it_does_not_reach() {
    pair_on_each_medium("reach-shown", |[alike, other]| {
        let [_, eco] = [&alike, &other].map(|world| {
            let draft = cut(world, "eco").branch();
            assert!(approves(&world.session("alice").on_branch(draft), "D1"));
            draft
        });
        publish_elsewhere(&other, eco, "B7");

        let seen = shown_to_carol(&alike);
        assert_eq!(
            seen,
            shown_to_carol(&other),
            "carol is shown the same of both"
        );
        assert!(
            seen.contains("D1"),
            "carol is shown what she reaches: {seen}"
        );
        // A branch auditor reads the whole product, the other site's document too.
        let hugo = other.session("hugo");
        let whole = hugo
            .branches()
            .diff(
                &RefSpec::Head(hugo.branch()),
                &RefSpec::Branch(named("eco")),
            )
            .expect("the whole diff reads");
        assert!(format!("{whole:?}").contains("B7"), "{whole:?}");
    });
}

/// What jade, who may read branches but not merge, merges `draft` with.
fn reviewed_by_jade(world: &ForkedHome, draft: Branch) -> MergeReview {
    let jade = world.session("jade");
    match jade.branches().preview_merge(jade.branch(), draft) {
        Ok(PreviewOutcome::Preview(preview)) => *preview.review().expect("a whole preview"),
        other => panic!("the preview decides: {other:?}"),
    }
}

#[test]
fn a_principal_without_the_merge_ability_merges_only_what_it_reaches() {
    on_each_medium("reach-merge", |world| {
        let within = cut(&world, "within").branch();
        assert!(approves(&world.session("alice").on_branch(within), "D1"));
        let beyond = cut(&world, "beyond").branch();
        publish_elsewhere(&world, beyond, "B7");
        let jade = world.session("jade");
        let main = jade.branch();
        let at = jade.branches().observe(main).unwrap().revision();

        let refused = jade
            .branches()
            .merge(main, beyond, &reviewed_by_jade(&world, beyond));
        assert!(
            matches!(refused, Err(BranchDenial::RebacReachInsufficient)),
            "the other site's document is beyond jade's reach: {refused:?}"
        );
        assert_eq!(
            jade.branches().observe(main).unwrap().revision(),
            at,
            "nothing moved"
        );

        let merged = jade
            .branches()
            .merge(main, within, &reviewed_by_jade(&world, within));
        assert!(
            matches!(merged, Ok(MergeOutcome::Merged { .. })),
            "{merged:?}"
        );
        assert!(approved(&world.session("carol"), "D1"));
    });
}

#[test]
fn a_promotion_admits_every_change_of_the_fork_again_under_its_promoter() {
    on_each_medium("reach-promotion", |world| {
        let fork = world
            .fork("admin", ForkSpec::sandbox("staging/roles"))
            .expect("a fork");
        let inside = fork
            .session(&world.principal("admin"), &world.scope())
            .expect("the creator acts in its fork");
        // An assignment is a record of a kind no reach covers.
        assign(&inside, "carol-approves-d2", 4, "approver", "D2");
        drop(inside);
        let jade = world.session("jade");
        let main = jade.branch();
        let at = jade.branches().observe(main).unwrap().revision();
        let key = jade
            .branches()
            .allocate_promotion_key(&fork, main, at)
            .expect("reading branches allocates a key");

        let refused = jade.branches().promote_from_fork(&fork, main, at, key);
        assert!(
            matches!(refused, Err(BranchDenial::RebacReachInsufficient)),
            "the fork's assignment is beyond jade's reach: {refused:?}"
        );
        assert_eq!(
            jade.branches().observe(main).unwrap().revision(),
            at,
            "nothing moved"
        );
        assert_eq!(
            jade.branches().recover_promotion(key).unwrap(),
            PromotionFate::Pending,
            "a refused promotion keeps its key"
        );

        let settled = world
            .session("hugo")
            .branches()
            .promote_from_fork(&fork, main, at, key)
            .expect("the merge ability admits every change");
        assert_eq!(settled.settled_revision().get(), at.get() + 1);
    });
}

#[test]
fn a_principal_without_the_merge_ability_approves_only_a_proposal_it_reaches() {
    on_each_medium("reach-approval", |world| {
        let within = cut(&world, "within").branch();
        assert!(approves(&world.session("alice").on_branch(within), "D1"));
        let beyond = cut(&world, "beyond").branch();
        publish_elsewhere(&world, beyond, "B7");
        let hugo = world.session("hugo");
        let main = hugo.branch();
        let proposed = |draft, key: &str| {
            let at = hugo.branches().observe(main).unwrap().revision();
            let key = BranchRequestKey::new(key).unwrap();
            let outcome = hugo.branches().propose_merge(main, at, draft, key).unwrap();
            let ProposeOutcome::Proposed(proposal) = outcome else {
                panic!("the proposal is clean");
            };
            let digest = hugo
                .branches()
                .review_packet(proposal.id())
                .unwrap()
                .digest();
            (proposal, digest, at)
        };
        let jade = world.session("jade");
        let (outside, digest, at) = proposed(beyond, "beyond");
        let key = BranchRequestKey::new("jade-beyond").unwrap();
        let refused = jade
            .branches()
            .approve_merge(main, &outside, digest, at, key);
        assert!(
            matches!(refused, Err(BranchDenial::RebacReachInsufficient)),
            "the other site's document is beyond jade's reach: {refused:?}"
        );
        let (inside, digest, at) = proposed(within, "within");
        let key = BranchRequestKey::new("jade-within").unwrap();
        let landed = jade
            .branches()
            .approve_merge(main, &inside, digest, at, key);
        assert_eq!(
            landed.expect("jade reaches D1").settled_revision().get(),
            at.get() + 1
        );
        assert!(approved(&world.session("carol"), "D1"));
    });
}
