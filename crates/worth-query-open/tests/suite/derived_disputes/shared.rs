//! Neither parent sees an overlap. The merged positions put the two
//! pre-existing rules within one unit, with no disputed field.
use super::*;
use worth_query_ops::{OpsConflictReviewExt, OpsReadExt};
use DerivedChoice::{FirstBeforeSecond, SecondBeforeFirst};

fn move_rule(w: &World, branch: BranchId, rule: RuleId, position: i64) {
    let branches = w.actor.branches();
    branches.switch(branch).unwrap();
    w.actor
        .act(Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![PolicyOp::SetRulePosition {
                rule,
                position,
            }])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    branches.switch(MAIN).unwrap();
}

fn converge(w: &World) -> (BranchId, [RuleId; 2]) {
    let a = insert_at(&w.actor, MAIN, w.reports, b"a", Allow, 0);
    let b = insert_at(&w.actor, MAIN, w.reports, b"b", Deny, 10);
    let fork = w.actor.branches().create("move-b").unwrap();
    move_rule(w, MAIN, a, 5);
    move_rule(w, fork, b, 6);
    for (branch, x, y) in [(MAIN, 5, 10), (fork, 0, 6)] {
        let pin = w
            .actor
            .pin_at(worth_query_host::PinTarget::Branch(branch))
            .unwrap();
        assert_eq!(pin.view(a).unwrap().position, x);
        assert_eq!(pin.view(b).unwrap().position, y);
        assert_ne!(
            pin.output::<EffectivePolicy>(w.reports).unwrap(),
            Some(Ambiguous)
        );
    }
    (fork, [a, b])
}

#[test]
fn shared_rules_offer_the_same_canonical_edges_in_either_merge_order_and_land_as_chosen() {
    for direction in [FirstBeforeSecond, SecondBeforeFirst] {
        let disk = RamDisk::new();
        let w = World::new(&disk, "initial");
        let (fork, [a, b]) = converge(&w);
        let (first, second) = if a.id() < b.id() { (a, b) } else { (b, a) };
        let branches = w.actor.branches();
        for (target, source) in [(fork, MAIN), (MAIN, fork)] {
            branches.switch(target).unwrap();
            let review = branches
                .review(worth_query_host::ReviewTarget::Merge(source))
                .unwrap();
            assert!(review.conflicts().iter().all(|c| matches!(
                c,
                worth_query_host::Conflict::Relation {
                    directions: Some(_),
                    ..
                }
            )));
            assert_eq!(review.conflicts().len(), 1);
            let dispute = &review.conflicts()[0];
            let worth_query_host::Conflict::Relation {
                directions: Some(dirs),
                ..
            } = *dispute
            else {
                unreachable!()
            };
            assert_eq!(dirs, [FirstBeforeSecond, SecondBeforeFirst]);
            assert_eq!(
                dispute.alternative::<Precedes>(FirstBeforeSecond),
                Some((first, second))
            );
            assert_eq!(
                dispute.alternative::<Precedes>(SecondBeforeFirst),
                Some((second, first))
            );
            assert_eq!(dispute.alternative::<Precedes>(Side::Target), None);
            assert!(review
                .clone_merge()
                .unwrap()
                .resolve(dispute, Side::Source)
                .is_err());
        }
        let before_pin = w.actor.pin().unwrap();
        let review = branches
            .review(worth_query_host::ReviewTarget::Merge(fork))
            .unwrap();
        let choices = choose(&review, direction);
        assert_eq!(
            choices.chosen(&choices.conflicts()[0]).unwrap(),
            Some(worth_query_host::Resolution::Derived(direction))
        );
        assert!(choices.unresolved().unwrap().is_empty());
        let ready = {
            let mut _r = choices.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        };
        let (winner, loser, opposite) = if direction == FirstBeforeSecond {
            (first, second, SecondBeforeFirst)
        } else {
            (second, first, FirstBeforeSecond)
        };
        let edges = ready
            .with_candidate(|p| p.edge_diff_from(&before_pin))
            .unwrap();
        assert!(edges
            .iter()
            .any(|e| e.kind == worth_query_host::EdgeChangeKind::Added
                && e.from == winner.id()
                && e.to == loser.id()
                && e.relation == "policy.precedes"));
        let digest = ready.digest().unwrap();
        let other = choose(&review, opposite);
        let alternate = {
            let mut _r = other.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        };
        assert_ne!(digest, alternate.digest().unwrap());
        let _ = branches.save_merge_review_choices(&choices).unwrap();
        let (who, reports) = (w.actor.principal(), w.reports);
        worth_query_ops::OpsHome::new(&w.home).checkpoint().unwrap();
        drop((
            before_pin, review, ready, other, alternate, choices, branches,
        ));
        drop(w);
        let home = open(&disk);
        let actor = home.session(who).unwrap();
        let branches = actor.branches();
        let draft = branches.resume_merge_review(fork).unwrap().unwrap();
        let resumed = draft.clone_merge().unwrap();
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
            Some(worth_query_host::Resolution::Derived(direction))
        );
        branches
            .ref_transaction()
            .unwrap()
            .land(resumed.clone_merge().unwrap(), None)
            .unwrap();
        let pin = actor.pin().unwrap();
        let edges = pin.neighbors::<Precedes>(winner, 2).unwrap();
        assert_eq!(edges.steps().len(), 1);
        assert_eq!(edges.steps()[0].1.id().unwrap(), loser);
        assert!(pin
            .neighbors::<Precedes>(loser, 2)
            .unwrap()
            .steps()
            .is_empty());
        assert_eq!(
            pin.output::<EffectivePolicy>(reports).unwrap(),
            Some(if winner == a { Allow } else { Deny })
        );
    }
}

#[test]
fn carry_reopens_only_changed_endpoint_inputs() {
    use super::super::merge_review_drafts::carry_cases;
    let direction = |code| match code {
        1 => FirstBeforeSecond,
        2 => SecondBeforeFirst,
        _ => panic!("invalid endpoint choice"),
    };
    for [x, y, prior, expected] in carry_cases("endpointCases") {
        let w = World::new(&RamDisk::new(), "initial");
        let (fork, [a, b]) = converge(&w);
        let branches = w.actor.branches();
        let initial = branches
            .review(worth_query_host::ReviewTarget::Merge(fork))
            .unwrap();
        let selected = choose(&initial, direction(prior));
        let mut old = branches
            .review(worth_query_host::ReviewTarget::Merge(fork))
            .unwrap();
        let first_carry = old.carry_merge(&selected).unwrap();
        assert!(first_carry.is_empty());
        let choices = old.clone_merge().unwrap();
        let digest = {
            let mut _r = choices.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        }
        .digest()
        .unwrap();
        if x != 5 {
            move_rule(&w, MAIN, a, x);
        }
        if y != 6 {
            move_rule(&w, fork, b, y);
        }
        let mut current = branches
            .review(worth_query_host::ReviewTarget::Merge(fork))
            .unwrap();
        let carried = current.carry_merge(&choices).unwrap();
        assert_eq!(
            current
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
            1
        );
        assert_eq!(carried.len(), usize::from(expected == 0));
        assert_eq!(
            current
                .chosen(
                    current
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
            (expected != 0).then(|| worth_query_host::Resolution::Derived(direction(expected)))
        );
        let preview = {
            let mut _r = current.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        };
        if expected == 0 {
            assert!(!preview.conflicts().is_empty());
            assert!(branches
                .ref_transaction()
                .unwrap()
                .land(choices.clone_merge().unwrap(), None)
                .is_err());
        } else {
            assert_eq!(preview.digest().unwrap(), digest);
            assert!(preview.with_candidate(|_| Ok(())).is_ok());
        }
    }
}

#[test]
fn revoking_endpoint_disclosure_withholds_the_pair_and_blocks_old_and_carried_choices() {
    let w = World::new(&RamDisk::new(), "initial");
    let (fork, [a, b]) = converge(&w);
    let branches = w.other.branches();
    let old = branches
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    let choices = choose(&old, SecondBeforeFirst);
    let before = w.actor.pin().unwrap().commit();
    // Both rules share their owner's disclosure class.
    super::authority::hide_reports(&w);
    let mut hidden = branches
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    assert!(hidden.conflicts().iter().all(|c| !matches!(
        c,
        worth_query_host::Conflict::Relation {
            directions: Some(_),
            ..
        }
    )));
    let carried = hidden.carry_merge(&choices).unwrap();
    assert!(carried.is_empty());
    hidden
        .with_candidate(|pin| {
            assert!(!pin.exists(a)? && !pin.exists(b)?);
            Ok(())
        })
        .unwrap();
    assert!(branches
        .ref_transaction()
        .unwrap()
        .land(choices.clone_merge().unwrap(), None)
        .is_err());
    assert!(branches
        .ref_transaction()
        .unwrap()
        .land(hidden, None)
        .is_err());
    assert_eq!(w.actor.pin().unwrap().commit(), before);
}
