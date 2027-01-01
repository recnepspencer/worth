//! The review records only the decision. A governed merge writes the edge
//! and settles the action in the same commit.
use super::*;
use worth_query_ops::OpsConflictReviewExt;

#[test]
fn votes_do_not_transfer_to_another_direction() {
    let w = World::new(&RamDisk::new(), "proposed");
    w.disagree([b"local", b"remote"]);
    worth_query_ops::OpsHome::new(&w.home)
        .governance()
        .protect(MAIN, w.protection)
        .unwrap();
    let review = w.review();
    let branches = w.actor.branches();
    let ours = choose(&review, Side::Target);
    let theirs = choose(&review, Side::Source);
    let target = {
        let mut _r = ours.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    };
    let source = {
        let mut _r = theirs.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    };
    let vote = w
        .other
        .branches()
        .approve(target.proposal().unwrap())
        .unwrap();
    assert_ne!(source.digest().unwrap(), target.digest().unwrap());
    assert_eq!(
        branches
            .ref_transaction()
            .unwrap()
            .land(theirs.clone_merge().unwrap(), Some(&vote))
            .unwrap_err()
            .kind(),
        RefusalKind::Stale
    );
    assert!(
        matches!(branches.ref_transaction().unwrap().land(theirs.clone_merge().unwrap(), None),
        Err(ref __e) if __e.code() == "AUTHZ_QUORUM_UNMET")
    );
    let fresh = w
        .other
        .branches()
        .approve(source.proposal().unwrap())
        .unwrap();
    branches
        .ref_transaction()
        .unwrap()
        .land(theirs.clone_merge().unwrap(), Some(&fresh))
        .unwrap();
    assert_eq!(
        w.actor
            .pin()
            .unwrap()
            .output::<EffectivePolicy>(w.reports)
            .unwrap(),
        Some(Deny)
    );
}

#[test]
fn both_heads_and_rules_survive_a_saved_choice_and_cold_landing() {
    for (side, action) in [(Side::Target, Allow), (Side::Source, Deny)] {
        let disk = RamDisk::new();
        let w = World::new(&disk, "proposal");
        let [local, remote] = w.disagree([b"a", b"b"]);
        let (who, key, source) = (w.actor.principal(), w.reports, w.source);
        let target_before = w.actor.pin().unwrap().commit();
        let source_before = w
            .actor
            .pin_at(worth_query_host::PinTarget::Branch(source))
            .unwrap()
            .commit();
        let choices = choose(&w.review(), side);
        let branches = w.actor.branches();
        let digest = {
            let mut _r = choices.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        }
        .digest()
        .unwrap();
        let _ = branches.save_merge_review_choices(&choices).unwrap();
        let saved = branches.resume_merge_review(source).unwrap().unwrap();
        assert_eq!(
            saved
                .chosen(
                    saved
                        .conflicts()
                        .iter()
                        .find(|c| matches!(
                            c,
                            worth_query_host::Conflict::Relation {
                                directions: Some(_),
                                ..
                            }
                        ))
                        .unwrap()
                )
                .unwrap(),
            Some(worth_query_host::Resolution::Derived(side.into()))
        );
        assert!(w
            .other
            .branches()
            .resume_merge_review(source)
            .unwrap()
            .is_none());
        worth_query_ops::OpsHome::new(&w.home).checkpoint().unwrap();
        drop(w);

        let home = open(&disk);
        let actor = home.session(who).unwrap();
        assert_eq!(actor.pin().unwrap().commit(), target_before);
        assert_eq!(
            actor
                .pin_at(worth_query_host::PinTarget::Branch(source))
                .unwrap()
                .commit(),
            source_before
        );
        let branches = actor.branches();
        let draft = branches.resume_merge_review(source).unwrap().unwrap();
        let (resumed, saved) = (draft.clone_merge().unwrap(), draft.digest().unwrap());
        assert_eq!(saved, digest);
        assert_eq!(
            draft
                .chosen(
                    draft
                        .conflicts()
                        .iter()
                        .find(|c| matches!(
                            c,
                            worth_query_host::Conflict::Relation {
                                directions: Some(_),
                                ..
                            }
                        ))
                        .unwrap()
                )
                .unwrap(),
            Some(worth_query_host::Resolution::Derived(side.into()))
        );
        let ready = {
            let mut _r = resumed.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        };
        assert_eq!(ready.digest().unwrap(), digest);
        assert!(ready.conflicts().iter().all(|c| !matches!(
            c,
            worth_query_host::Conflict::Relation {
                directions: Some(_),
                ..
            }
        )));
        branches
            .ref_transaction()
            .unwrap()
            .land(resumed.clone_merge().unwrap(), None)
            .unwrap();
        let merged = actor.pin().unwrap().commit();
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        drop((actor, home));

        let home = open(&disk);
        let actor = home.session(who).unwrap();
        let pin = actor.pin().unwrap();
        assert_eq!(pin.commit(), merged);
        assert_eq!(
            actor
                .history()
                .commit_info(merged)
                .unwrap()
                .unwrap()
                .parents(),
            [target_before, source_before]
        );
        assert!(actor
            .branches()
            .resume_merge_review(source)
            .unwrap()
            .is_none());
        let target = actor
            .pin_at(worth_query_host::PinTarget::Commit(target_before))
            .unwrap();
        let incoming = actor
            .pin_at(worth_query_host::PinTarget::Branch(source))
            .unwrap();
        assert_eq!(incoming.commit(), source_before);
        assert_eq!(target.output::<EffectivePolicy>(key).unwrap(), Some(Allow));
        assert_eq!(incoming.output::<EffectivePolicy>(key).unwrap(), Some(Deny));
        assert!(!target.exists(remote).unwrap());
        assert!(!incoming.exists(local).unwrap());
        assert_eq!(pin.view(local).unwrap().action.present(), Some(Allow));
        assert_eq!(pin.view(remote).unwrap().action.present(), Some(Deny));
        let (winner, loser) = if side == Side::Target {
            (local, remote)
        } else {
            (remote, local)
        };
        let edges = pin.neighbors::<Precedes>(winner, 2).unwrap();
        assert_eq!(edges.steps().len(), 1);
        assert_eq!(edges.steps()[0].1.id().unwrap(), loser);
        assert!(pin
            .neighbors::<Precedes>(loser, 2)
            .unwrap()
            .steps()
            .is_empty());
        assert_eq!(pin.output::<EffectivePolicy>(key).unwrap(), Some(action));
    }
}

#[test]
fn changing_ids_and_reversing_the_branches_preserves_each_actions_meaning() {
    let mut orders = Vec::new();
    for (label, ids) in [
        ("alpha", [b"a".as_slice(), b"b".as_slice()]),
        ("omega", [b"b", b"a"]),
    ] {
        let w = World::new(&RamDisk::new(), label);
        let [local, remote] = w.disagree(ids);
        orders.push(local.id() < remote.id());
        for (target, source, actions) in [
            (MAIN, w.source, [Allow, Deny]),
            (w.source, MAIN, [Deny, Allow]),
        ] {
            w.actor.branches().switch(target).unwrap();
            let review = w
                .actor
                .branches()
                .review(worth_query_host::ReviewTarget::Merge(source))
                .unwrap();
            assert_eq!(
                review
                    .with_candidate(|p| p.output::<EffectivePolicy>(w.reports))
                    .unwrap(),
                Some(Ambiguous)
            );
            for (side, expected) in [Side::Target, Side::Source].into_iter().zip(actions) {
                let choices = choose(&review, side);
                assert_eq!(
                    choices
                        .with_candidate(|p| p.output::<EffectivePolicy>(w.reports))
                        .unwrap(),
                    Some(expected)
                );
            }
        }
    }
    assert_ne!(orders[0], orders[1], "the test really reversed row order");
}

#[test]
fn a_partial_draft_leaves_the_other_dispute_open_and_protection_still_binds() {
    let w = World::new(&RamDisk::new(), "both");
    w.disagree([b"a", b"b"]);
    insert(&w.actor, MAIN, w.billing, b"c", Allow);
    insert(&w.actor, w.source, w.billing, b"d", Deny);
    let before = w.actor.pin().unwrap().commit();
    let branches = w.actor.branches();
    let review = w.review();
    assert_eq!(
        review
            .conflicts()
            .iter()
            .filter(|c| matches!(
                c,
                worth_query_host::Conflict::Relation {
                    directions: Some(_),
                    ..
                }
            ))
            .count(),
        2
    );
    let reports = review
        .conflicts()
        .iter()
        .find(|d| {
            matches!(
                d,
                worth_query_host::Conflict::Relation {
                    directions: Some(_),
                    ..
                }
            ) && d.entity() == w.reports.id()
        })
        .unwrap();
    let mut partial = review.clone_merge().unwrap();
    partial.resolve(reports, Side::Target).unwrap();
    let digest = {
        let mut _r = partial.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    }
    .digest()
    .unwrap();
    let _ = branches.save_merge_review_choices(&partial).unwrap();
    let draft = branches.resume_merge_review(w.source).unwrap().unwrap();
    let (saved, expected) = (draft.clone_merge().unwrap(), draft.digest().unwrap());
    assert_eq!(digest, expected);
    let next = {
        let mut _r = saved.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    };
    let next_derived: Vec<_> = next
        .conflicts()
        .iter()
        .filter(|c| {
            matches!(
                c,
                worth_query_host::Conflict::Relation {
                    directions: Some(_),
                    ..
                }
            )
        })
        .collect();
    assert_eq!(next_derived.len(), 1);
    assert_eq!(next_derived[0].entity(), w.billing.id());
    assert!(
        matches!(branches.ref_transaction().unwrap().land(saved.clone_merge().unwrap(), None),
        Err(ref __e) if __e.code() == "REL_MERGE_CONFLICTS")
    );
    let complete = choose(&next, Side::Source);
    let ready = {
        let mut _r = complete.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    };
    assert!(ready.conflicts().iter().all(|c| !matches!(
        c,
        worth_query_host::Conflict::Relation {
            directions: Some(_),
            ..
        }
    )));
    let governance = worth_query_ops::OpsHome::new(&w.home).governance();
    governance
        .protect(MAIN, BranchProtection::open().forbid_merge_into())
        .unwrap();
    assert!(branches
        .ref_transaction()
        .unwrap()
        .land(complete.clone_merge().unwrap(), None)
        .is_err());
    assert_eq!(w.actor.pin().unwrap().commit(), before);
    governance.protect(MAIN, BranchProtection::open()).unwrap();
    branches
        .ref_transaction()
        .unwrap()
        .land(complete.clone_merge().unwrap(), None)
        .unwrap();
    let pin = w.actor.pin().unwrap();
    assert_eq!(
        pin.output::<EffectivePolicy>(w.reports).unwrap(),
        Some(Allow)
    );
    assert_eq!(
        pin.output::<EffectivePolicy>(w.billing).unwrap(),
        Some(Deny)
    );
}

#[test]
fn editing_either_rule_reopens_the_same_derived_edge() {
    let w = World::new(&RamDisk::new(), "incoming");
    let [local, remote] = w.disagree([b"a", b"b"]);
    let branches = w.actor.branches();
    let before = w.review();
    let choices = choose(&before, Side::Source);
    let mut same = w.review();
    let carried = same.carry_merge(&choices).unwrap();
    assert!(carried.is_empty());
    assert_eq!(
        same.chosen(
            same.conflicts()
                .iter()
                .find(|c| matches!(
                    c,
                    worth_query_host::Conflict::Relation {
                        directions: Some(_),
                        ..
                    }
                ))
                .unwrap()
        )
        .unwrap(),
        Some(worth_query_host::Resolution::Derived(
            DerivedChoice::SourceBeforeTarget
        ))
    );
    for (branch, rule) in [(MAIN, local), (w.source, remote)] {
        branches.switch(branch).unwrap();
        w.actor
            .act(Edit {
                ops: worth_query_decl::BoundedVec::new(vec![PolicyOp::SetRuleAction {
                    rule,
                    action: Ambiguous,
                }])
                .unwrap(),
            })
            .unwrap();
        branches.switch(MAIN).unwrap();
        let mut now = w.review();
        let carried = now.carry_merge(&choices).unwrap();
        assert_eq!(carried.len(), 1);
        let reopened = &carried[0];
        assert_eq!(
            reopened.alternative::<Precedes>(Side::Source),
            Some((remote, local))
        );
        assert_eq!(now.chosen(reopened).unwrap(), None);
        now.resolve(reopened, Side::Target).unwrap();
        w.actor.branches().switch(branch).unwrap();
        let head = w.actor.branch_head().expect("edited branch head");
        w.actor.history().undo(&head).unwrap();
        w.actor.branches().switch(MAIN).unwrap();
    }
}

mod review;
