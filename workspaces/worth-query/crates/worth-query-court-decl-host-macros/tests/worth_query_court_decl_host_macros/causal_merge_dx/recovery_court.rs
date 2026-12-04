use super::atomic_merge_court::{assert_target, diverged, merge, reopen};
use super::measure::refusing_to_measure;
use super::*;
use worth_query_host::facade::branches::{BranchRequestKey, MergeOutcome, ProposeOutcome};

#[test]
fn producer_refusal_preserves_the_head_and_allows_a_retry() {
    for directory in [None, Some(temp_home("merge-producer-refusal"))] {
        let workshop = Workshop::open(directory.as_deref());
        let session = workshop.session();
        let main = session.branch();
        let branches = session.branches();
        let side = diverged(&workshop, &session);
        let before = branches.observe(main).unwrap().revision();
        let at = branches
            .open_change_stream(main, None)
            .unwrap()
            .checkpoint();
        let key = |name| BranchRequestKey::new(name).unwrap();
        let Ok(ProposeOutcome::Proposed(proposal)) =
            branches.propose_merge(main, before, side, key("propose"))
        else {
            panic!("the merge can be proposed");
        };
        let digest = branches.review_packet(proposal.id()).unwrap().digest();

        let refused = refusing_to_measure(|| {
            branches.approve_merge(main, &proposal, digest, before, key("approve"))
        });
        assert!(refused.is_err(), "{refused:?}");
        assert_eq!(branches.observe(main).unwrap().revision(), before);
        assert_target(&session, program::DEPTH);
        drop(session);

        let workshop = reopen(workshop, directory.as_deref());
        let session = workshop.session();
        let main = session.branch();
        let branches = session.branches();
        assert_eq!(branches.observe(main).unwrap().revision(), before);
        assert_target(&session, program::DEPTH);
        let approved = branches
            .approve_merge(main, &proposal, digest, before, key("approve"))
            .unwrap();
        assert_eq!(
            approved.settled_revision(),
            branches.observe(main).unwrap().revision()
        );
        assert_eq!(
            branches
                .open_change_stream(main, Some(&at))
                .unwrap()
                .commits()
                .len(),
            1
        );
        assert_target(&session, 7);
        drop(session);
        workshop.close();
        if let Some(path) = directory {
            std::fs::remove_dir_all(path).unwrap();
        }
    }
}

#[test]
fn a_principal_that_may_not_read_branches_learns_no_output_from_recomputing() {
    let workshop = Workshop::open(None);
    let session = workshop.session();
    let side = diverged(&workshop, &session);
    assert!(matches!(merge(&session, side), MergeOutcome::Merged { .. }));
    let refused = workshop
        .visitor()
        .branches()
        .recompute_outputs(session.branch());
    assert!(refused.undecided().is_some(), "{refused:?}");
    assert!(refused.recomputed().is_empty() && refused.unsettled().is_empty());
    assert_eq!(refused.settled_revision(), None);
}

#[test]
fn a_merge_revert_recomputes_the_output_against_its_named_parent() {
    use worth_query_host::facade::branches::{CherryPickParent, PatchOutcome, RefSpec};

    for (parent, width, depth) in [(0, 4, program::DEPTH), (1, program::WIDTH, 7)] {
        let workshop = Workshop::open(None);
        let session = workshop.session();
        let main = session.branch();
        let side = diverged(&workshop, &session);
        let branches = session.branches();
        let MergeOutcome::Merged {
            commit: Some(commit),
            revision,
            ..
        } = merge(&session, side)
        else {
            panic!("the reviewed merge discloses its commit");
        };
        assert_target(&session, 7);
        let reference = RefSpec::History(commit);
        let revert = || {
            branches.revert_commit(
                main,
                revision,
                &reference,
                CherryPickParent::Mainline(parent),
            )
        };
        assert!(refusing_to_measure(revert).is_err());
        assert_eq!(branches.observe(main).unwrap().revision(), revision);
        assert_target(&session, 7);

        let PatchOutcome::Applied {
            revision: next,
            recomputed,
            ..
        } = revert().unwrap()
        else {
            panic!("the revert against the named parent applies");
        };
        assert_eq!(next.get(), revision.get() + 1);
        assert!(recomputed.is_complete());
        let authored = part(&session, 2);
        assert_eq!((authored.width, authored.depth), (width, depth));
        assert_eq!(footprint(&session, 2), Some(width * depth));
        assert_eq!(measure(&workshop, &session, 2), 0);
        drop(session);
        workshop.close();
    }
}
