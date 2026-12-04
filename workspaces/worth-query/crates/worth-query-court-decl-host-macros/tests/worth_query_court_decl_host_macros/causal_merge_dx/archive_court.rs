//! A portable review carries the authored change alongside a derived history.
use worth_query_host::facade::branches::{BranchName, BranchRequestKey, ProposeOutcome};

use super::atomic_merge_court::{assert_target, diverged};
use super::*;

#[test]
fn archived_derived_history_recomputes_the_approved_output() {
    let workshop = Workshop::open(None);
    let session = workshop.session();
    let main = session.branch();
    let side = diverged(&workshop, &session);
    let source = session.clone().on_branch(side);
    assert_eq!(measure(&workshop, &source, 2), 1);
    assert_eq!(footprint(&source, 2), Some(part(&source, 2).width * 7));
    drop(source);

    let branches = session.branches();
    let at = branches.observe(main).unwrap().revision();
    let ProposeOutcome::Proposed(proposal) = branches
        .propose_merge(
            main,
            at,
            side,
            BranchRequestKey::new("offline measurement").unwrap(),
        )
        .unwrap()
    else {
        panic!("the authors changed independent dimensions");
    };
    let archive = branches.export_review_archive(proposal.id()).unwrap();
    proposal
        .cancel(&session)
        .map_err(|(_, denial)| denial)
        .unwrap();
    branches
        .delete_branch(&BranchName::new("side").unwrap())
        .unwrap();

    let imported = branches
        .import_review_archive(archive.bytes(), archive.digest())
        .unwrap();
    let review = branches.review_packet(imported.id()).unwrap();
    branches
        .approve_merge(
            main,
            &imported,
            review.digest(),
            at,
            BranchRequestKey::new("settle measurement").unwrap(),
        )
        .unwrap();
    assert_target(&session, 7);
}
