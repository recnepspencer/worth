//! A pick, a revert and an approved review each measure again the footprint
//! whose part they changed, and only that one.
use worth_query_host::facade::branches::{
    AspectValue, BranchName, BranchRequestKey, CherryPickOptions, CherryPickParent, PatchOutcome,
    ProposeOutcome, RecomputedOutputs, RefSpec,
};

use super::program::PART_IDS;
use super::sizing::{Deepen, Widen};
use super::*;

type Branch = worth_query_host::facade::product::WorthQueryProductBranch;

/// Keep `branch` where it is with a branch cut there, so an edge that ends or
/// starts at its head stays retained, as a release branch would keep it.
fn keep(session: &Session<'_>, branch: Branch, keeper: &str) {
    let branches = session.branches();
    let at = branches.observe(branch).unwrap().revision();
    let name = BranchName::new(keeper).unwrap();
    branches.create_branch(branch, &name, at).unwrap();
}

/// Run `edit` on `branch` and return its commit, with both ends of its edge kept.
fn kept_edit(
    session: &Session<'_>,
    branch: Branch,
    keeper: &str,
    edit: impl FnOnce(&Session<'_>),
) -> RefSpec {
    let on = session.clone().on_branch(branch);
    keep(session, branch, &format!("{keeper}-before"));
    edit(&on);
    keep(session, branch, &format!("{keeper}-after"));
    RefSpec::History(
        on.branches()
            .disclose_head(branch)
            .expect("a head is disclosed"),
    )
}

fn moved_only(recomputed: &RecomputedOutputs, part: u64) {
    let keys: Vec<_> = recomputed
        .recomputed()
        .iter()
        .map(|one| one.key())
        .collect();
    assert_eq!(keys, [&AspectValue::UInt64(part)], "{recomputed:?}");
    assert!(recomputed.is_complete(), "{recomputed:?}");
}

#[test]
fn a_pick_a_revert_and_an_approval_measure_again_what_they_moved() {
    for directory in [None, Some(temp_home("directed-composite"))] {
        let workshop = Workshop::open(directory.as_deref());
        let revision = settle_directed_moves(&workshop);
        let workshop = super::atomic_merge_court::reopen(workshop, directory.as_deref());
        let session = workshop.session();
        assert_eq!(
            session
                .branches()
                .observe(session.branch())
                .unwrap()
                .revision()
                .get(),
            revision
        );
        assert_eq!(footprint(&session, 1), Some(WIDTH * DEPTH));
        assert_eq!(footprint(&session, 2), Some(8 * DEPTH));
        assert_eq!(footprint(&session, 3), Some(WIDTH * 5));
        assert_fresh(&session);
        drop(session);
        workshop.close();
        if let Some(path) = directory {
            std::fs::remove_dir_all(path).unwrap();
        }
    }
}

fn settle_directed_moves(workshop: &Workshop) -> u64 {
    let session = workshop.session();
    let branches = session.branches();
    let main = session.branch();
    for id in PART_IDS {
        assert_eq!(measure(workshop, &session, id), 1);
    }
    let head = |of| branches.observe(of).unwrap().revision();
    let side = branches
        .create_branch(main, &BranchName::new("side").unwrap(), head(main))
        .unwrap()
        .branch();
    let on_side = session.clone().on_branch(side);
    let deepened = kept_edit(&session, side, "deepened", |on| {
        on.run(Deepen { part: 3, depth: 5 }).unwrap();
    });

    // A disclosed commit is resolved by a session on the branch it is of.
    let before_pick = head(main);
    let picked = on_side.branches().cherry_pick(
        main,
        head(main),
        &deepened,
        CherryPickParent::Single,
        CherryPickOptions::default(),
    );
    let Ok(PatchOutcome::Applied {
        revision,
        recomputed,
        ..
    }) = &picked
    else {
        panic!("the pick applies: {picked:?}");
    };
    moved_only(recomputed, 3);
    assert_eq!(revision.get(), before_pick.get() + 1);
    assert_eq!(*revision, head(main), "the pick's revision is the head's");
    assert_eq!(footprint(&session, 3), Some(WIDTH * 5));

    let widened = kept_edit(&session, main, "widened", |on| {
        on.run(Widen { part: 1, width: 9 }).unwrap();
    });
    assert_eq!(measure(workshop, &session, 1), 1);
    let before_revert = head(main);
    let reverted = branches.revert_commit(main, head(main), &widened, CherryPickParent::Single);
    let Ok(PatchOutcome::Applied {
        revision,
        recomputed,
        ..
    }) = &reverted
    else {
        panic!("the revert applies: {reverted:?}");
    };
    moved_only(recomputed, 1);
    assert_eq!(revision.get(), before_revert.get() + 1);
    assert_eq!(*revision, head(main), "the revert's revision is the head's");
    assert_eq!(footprint(&session, 1), Some(WIDTH * DEPTH));

    on_side.run(Widen { part: 2, width: 8 }).unwrap();
    let key = |name| BranchRequestKey::new(name).unwrap();
    let proposal = match branches.propose_merge(main, head(main), side, key("approve")) {
        Ok(ProposeOutcome::Proposed(proposal)) => proposal,
        Ok(_) => panic!("the merge proposes without a conflict"),
        Err(denial) => panic!("the merge is proposed: {denial:?}"),
    };
    let digest = branches.review_packet(proposal.id()).unwrap().digest();
    let before_approval = head(main);
    let approved = branches
        .approve_merge(main, &proposal, digest, head(main), key("settle"))
        .expect("the approval settles");
    moved_only(approved.recomputation(), 2);
    assert_eq!(approved.settled_revision().get(), before_approval.get() + 1);
    assert_eq!(approved.settled_revision(), head(main));
    assert_fresh(&session);
    head(main).get()
}

use super::program::{DEPTH, WIDTH};
