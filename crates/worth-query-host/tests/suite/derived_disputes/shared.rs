//! Neither parent sees an overlap. The merged positions put the two
//! pre-existing rules within one unit, with no disputed field.
use super::*;
use DerivedChoice::{FirstBeforeSecond, SecondBeforeFirst};

fn move_rule(w: &World, branch: BranchId, rule: RuleId, position: i64) {
    let branches = w.actor.branches();
    branches.switch(branch).unwrap();
    w.actor
        .act::<Edit, _>(Run::Fresh, rule.id(), None, |d| {
            d.set(rule, Rule::POSITION, position)
        })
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
        let pin = w.actor.pin_branch(branch).unwrap();
        assert_eq!(pin.view(a).unwrap().position, x);
        assert_eq!(pin.view(b).unwrap().position, y);
        assert_ne!(
            pin.produced::<EffectivePolicy, _>(w.reports).unwrap(),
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
            let review = branches.preview_merge(source, None).unwrap();
            assert!(review.conflicts().is_empty());
            assert!(review.landed().is_none());
            assert_eq!(review.derived_conflicts().len(), 1);
            let dispute = &review.derived_conflicts()[0];
            assert_eq!(dispute.directions(), [FirstBeforeSecond, SecondBeforeFirst]);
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
                .choose_derived(&mut review.resolutions(), dispute, Side::Source)
                .is_err());
        }
        let review = branches.preview_merge(fork, None).unwrap();
        let choices = choose(&review, direction);
        let ready = branches.preview_merge(fork, Some(&choices)).unwrap();
        let (winner, loser, opposite) = if direction == FirstBeforeSecond {
            (first, second, SecondBeforeFirst)
        } else {
            (second, first, FirstBeforeSecond)
        };
        assert!(ready.landed_edges().unwrap().iter().any(|e| e.added
            && e.from == winner.id()
            && e.to == loser.id()
            && e.relation == "policy.precedes"));
        let digest = ready.digest();
        let other = choose(&review, opposite);
        let alternate = branches.preview_merge(fork, Some(&other)).unwrap();
        assert_ne!(digest, alternate.digest());
        branches
            .save_merge_review_choices(fork, &choices, digest)
            .unwrap();
        let (who, reports) = (w.actor.principal(), w.reports);
        w.home.checkpoint().unwrap();
        drop(w);
        let home = open(&disk);
        let actor = home.session(who).unwrap();
        let branches = actor.branches();
        let draft = branches.resume_merge_review(fork).unwrap().unwrap();
        let resumed = draft.resolutions();
        assert_eq!(
            draft
                .chosen_derived(&resumed, &draft.derived_conflicts()[0])
                .unwrap(),
            Some(direction)
        );
        branches
            .merge_branch(fork, Some(&resumed), Some(digest), None)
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
            pin.produced::<EffectivePolicy, _>(reports).unwrap(),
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
        let initial = branches.preview_merge(fork, None).unwrap();
        let selected = choose(&initial, direction(prior));
        let old = branches.preview_merge(fork, None).unwrap();
        let first_carry = old.carry(&initial, &selected).unwrap();
        assert!(first_carry.reopened.derived.is_empty());
        let choices = first_carry.choices;
        let digest = branches
            .preview_merge(fork, Some(&choices))
            .unwrap()
            .digest();
        if x != 5 {
            move_rule(&w, MAIN, a, x);
        }
        if y != 6 {
            move_rule(&w, fork, b, y);
        }
        let current = branches.preview_merge(fork, None).unwrap();
        let carried = current.carry(&old, &choices).unwrap();
        assert_eq!(current.derived_conflicts().len(), 1);
        assert_eq!(carried.reopened.derived.len(), usize::from(expected == 0));
        assert_eq!(
            current
                .chosen_derived(&carried.choices, &current.derived_conflicts()[0])
                .unwrap(),
            (expected != 0).then(|| direction(expected))
        );
        let preview = branches
            .preview_merge(fork, Some(&carried.choices))
            .unwrap();
        if expected == 0 {
            assert!(preview.landed().is_none());
            assert!(branches
                .merge_branch(fork, Some(&choices), Some(digest), None)
                .is_err());
        } else {
            assert_eq!(preview.digest(), digest);
            assert!(preview.landed().is_some());
        }
    }
}

#[test]
fn revoking_endpoint_disclosure_withholds_the_pair_and_blocks_old_and_carried_choices() {
    let w = World::new(&RamDisk::new(), "initial");
    let (fork, [a, b]) = converge(&w);
    let branches = w.other.branches();
    let old = branches.preview_merge(fork, None).unwrap();
    let choices = choose(&old, SecondBeforeFirst);
    let before = w.actor.pin().unwrap().commit();
    // Both rules share their owner's disclosure class.
    super::authority::hide_reports(&w);
    let hidden = branches.preview_merge(fork, None).unwrap();
    assert!(hidden.derived_conflicts().is_empty());
    let carried = hidden.carry(&old, &choices).unwrap();
    assert!(carried.reopened.derived.is_empty());
    hidden
        .with_candidate(&carried.choices, |pin| {
            assert!(!pin.exists(a)? && !pin.exists(b)?);
            Ok(())
        })
        .unwrap();
    assert!(branches
        .merge_branch(fork, Some(&choices), None, None)
        .is_err());
    assert!(branches
        .merge_branch(fork, Some(&carried.choices), None, None)
        .is_err());
    assert_eq!(w.actor.pin().unwrap().commit(), before);
}
