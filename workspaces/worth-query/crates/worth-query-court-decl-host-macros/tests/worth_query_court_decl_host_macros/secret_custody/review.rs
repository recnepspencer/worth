use std::sync::atomic::Ordering::Relaxed;
use worth_query_host::{
    facade::branches::{BranchName, BranchRequestKey, ProposeOutcome, RefSpec, SemanticChange},
    Home,
};

use super::{authored, config, session, ObservedProvider, CANARY};

#[test]
fn diffs_and_merge_review_project_secret_summaries_without_opening_keys() {
    let provider = ObservedProvider::with_key();
    let home = Home::open_memory(config().with_kms_provider(provider.clone())).unwrap();
    let owner = session(&home, "owner");
    owner.run_with_key(authored(1), &1).unwrap();
    let branches = owner.branches();
    let main = home.active_branch();
    let head = branches.observe(main).unwrap().revision();
    let side = branches
        .create_branch(main, &BranchName::new("rotation-candidate").unwrap(), head)
        .unwrap()
        .branch();
    owner
        .clone()
        .on_branch(side)
        .run_with_key(authored(1), &2)
        .unwrap();

    let diff = branches
        .diff(&RefSpec::Head(main), &RefSpec::Head(side))
        .unwrap();
    let [SemanticChange::SecretField {
        before: Some(before),
        after: Some(after),
        ..
    }] = diff.changes()
    else {
        panic!("expected only the secret summary to change: {diff:?}");
    };
    assert_ne!(before.digest, after.digest);
    let propose = |name| {
        let head = branches.observe(main).unwrap().revision();
        branches
            .propose_merge(main, head, side, BranchRequestKey::new(name).unwrap())
            .unwrap()
    };
    let ProposeOutcome::Proposed(proposal) = propose("clean") else {
        panic!("expected the one-sided change to yield a proposal");
    };
    let packet = branches.review_packet(proposal.id()).unwrap();
    owner.run_with_key(authored(1), &3).unwrap();
    let ProposeOutcome::Conflicted(mut conflict) = propose("conflicted") else {
        panic!("the two reauthored fields must conflict");
    };
    let field = conflict.next_unresolved(&owner).unwrap().unwrap();
    for rendered in [
        format!("{diff:?}"),
        format!("{packet:?}"),
        format!("{field:?}"),
    ] {
        assert!(!rendered.contains(CANARY));
        assert!(!rendered.contains("InlineBytes"));
    }
    assert_eq!(provider.unwraps.load(Relaxed), 0);
}
