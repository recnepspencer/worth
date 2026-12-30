//! The review records only the decision. A governed merge writes the edge
//! and settles the action in the same commit.
use super::*;

#[test]
fn votes_do_not_transfer_to_another_direction() {
    let w = World::new(&RamDisk::new(), "proposed");
    w.disagree([b"local", b"remote"]);
    w.home.governance().protect(MAIN, w.protection).unwrap();
    let review = w.review();
    let branches = w.actor.branches();
    let ours = choose(&review, Side::Target);
    let theirs = choose(&review, Side::Source);
    let target = ours.clone().refresh().unwrap().0;
    let source = theirs.clone().refresh().unwrap().0;
    let vote = w.other.branches().approve(target.proposal()).unwrap();
    assert_ne!(source.digest(), target.digest());
    assert_eq!(
        branches
            .ref_transaction()
            .unwrap()
            .land(theirs.clone(), Some(&vote))
            .unwrap_err()
            .kind(),
        RefusalKind::Stale
    );
    assert!(
        matches!(branches.ref_transaction().unwrap().land(theirs.clone(), None),
        Err(Error::Authz(e)) if matches!(*e, worth_authz::Error::QuorumUnmet { .. }))
    );
    let fresh = w.other.branches().approve(source.proposal()).unwrap();
    branches
        .ref_transaction()
        .unwrap()
        .land(theirs.clone(), Some(&fresh))
        .unwrap();
    assert_eq!(
        w.actor
            .pin()
            .unwrap()
            .produced::<EffectivePolicy, _>(w.reports)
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
        let source_before = w.actor.pin_branch(source).unwrap().commit();
        let choices = choose(&w.review(), side);
        let branches = w.actor.branches();
        let digest = choices.clone().refresh().unwrap().0.digest();
        let saved = branches.save_merge_review_choices(&choices).unwrap();
        assert_eq!(
            saved.chosen_derived(&saved.derived_conflicts()[0]).unwrap(),
            Some(side.into())
        );
        assert!(w
            .other
            .branches()
            .resume_merge_review(source)
            .unwrap()
            .is_none());
        w.home.checkpoint().unwrap();
        drop(w);

        let home = open(&disk);
        let actor = home.session(who).unwrap();
        assert_eq!(actor.pin().unwrap().commit(), target_before);
        assert_eq!(actor.pin_branch(source).unwrap().commit(), source_before);
        let branches = actor.branches();
        let draft = branches.resume_merge_review(source).unwrap().unwrap();
        let (resumed, saved) = (draft.clone(), draft.digest());
        assert_eq!(saved, digest);
        assert_eq!(
            draft.chosen_derived(&draft.derived_conflicts()[0]).unwrap(),
            Some(side.into())
        );
        let ready = resumed.clone().refresh().unwrap().0;
        assert_eq!(ready.digest(), digest);
        assert!(ready.derived_conflicts().is_empty());
        branches
            .ref_transaction()
            .unwrap()
            .land(resumed.clone(), None)
            .unwrap();
        let merged = actor.pin().unwrap().commit();
        home.checkpoint().unwrap();
        drop((actor, home));

        let home = open(&disk);
        let actor = home.session(who).unwrap();
        let pin = actor.pin().unwrap();
        assert_eq!(pin.commit(), merged);
        assert_eq!(
            actor.commit_info(merged).unwrap().unwrap().parents(),
            [target_before, source_before]
        );
        assert!(actor
            .branches()
            .resume_merge_review(source)
            .unwrap()
            .is_none());
        let target = actor.pin_at(target_before).unwrap();
        let incoming = actor.pin_branch(source).unwrap();
        assert_eq!(incoming.commit(), source_before);
        assert_eq!(
            target.produced::<EffectivePolicy, _>(key).unwrap(),
            Some(Allow)
        );
        assert_eq!(
            incoming.produced::<EffectivePolicy, _>(key).unwrap(),
            Some(Deny)
        );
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
        assert_eq!(
            pin.produced::<EffectivePolicy, _>(key).unwrap(),
            Some(action)
        );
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
            let review = w.actor.branches().review(source).unwrap();
            assert_eq!(
                review
                    .with_candidate(|p| p.produced::<EffectivePolicy, _>(w.reports))
                    .unwrap(),
                Some(Ambiguous)
            );
            for (side, expected) in [Side::Target, Side::Source].into_iter().zip(actions) {
                let choices = choose(&review, side);
                assert_eq!(
                    choices
                        .with_candidate(|p| p.produced::<EffectivePolicy, _>(w.reports))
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
    assert_eq!(review.derived_conflicts().len(), 2);
    let reports = review
        .derived_conflicts()
        .iter()
        .find(|d| d.subject() == w.reports.id())
        .unwrap();
    let mut partial = review.clone();
    partial.choose_derived(reports, Side::Target).unwrap();
    let digest = partial.clone().refresh().unwrap().0.digest();
    branches.save_merge_review_choices(&partial).unwrap();
    let draft = branches.resume_merge_review(w.source).unwrap().unwrap();
    let (saved, expected) = (draft.clone(), draft.digest());
    assert_eq!(digest, expected);
    let next = saved.clone().refresh().unwrap().0;
    assert_eq!(next.derived_conflicts().len(), 1);
    assert_eq!(next.derived_conflicts()[0].subject(), w.billing.id());
    assert!(
        matches!(branches.ref_transaction().unwrap().land(saved.clone(), None),
        Err(Error::Relational(e)) if matches!(*e, worth_relational::Error::MergeConflicts { conflicts: 1 }))
    );
    let complete = choose(&next, Side::Source);
    let ready = complete.clone().refresh().unwrap().0;
    assert!(ready.derived_conflicts().is_empty());
    let governance = w.home.governance();
    governance
        .protect(MAIN, BranchProtection::open().forbid_merge_into())
        .unwrap();
    assert!(branches
        .ref_transaction()
        .unwrap()
        .land(complete.clone(), None)
        .is_err());
    assert_eq!(w.actor.pin().unwrap().commit(), before);
    governance.protect(MAIN, BranchProtection::open()).unwrap();
    branches
        .ref_transaction()
        .unwrap()
        .land(complete.clone(), None)
        .unwrap();
    let pin = w.actor.pin().unwrap();
    assert_eq!(
        pin.produced::<EffectivePolicy, _>(w.reports).unwrap(),
        Some(Allow)
    );
    assert_eq!(
        pin.produced::<EffectivePolicy, _>(w.billing).unwrap(),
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
    let carried = same.carry(&choices).unwrap();
    assert!(carried.derived.is_empty());
    assert_eq!(
        same.chosen_derived(&same.derived_conflicts()[0]).unwrap(),
        Some(DerivedChoice::SourceBeforeTarget)
    );
    for (branch, rule) in [(MAIN, local), (w.source, remote)] {
        branches.switch(branch).unwrap();
        w.actor
            .act::<Edit, _>(Run::Fresh, rule.id(), None, |d| {
                d.set(rule, Rule::ACTION, Ambiguous)
            })
            .and_then(Acted::executed)
            .unwrap();
        branches.switch(MAIN).unwrap();
        let mut now = w.review();
        let carried = now.carry(&choices).unwrap();
        assert_eq!(carried.derived.len(), 1);
        let reopened = &carried.derived[0];
        assert_eq!(
            reopened.alternative::<Precedes>(Side::Source),
            Some((remote, local))
        );
        assert_eq!(now.chosen_derived(reopened).unwrap(), None);
        now.choose_derived(reopened, Side::Target).unwrap();
        w.actor.branches().switch(branch).unwrap();
        let head = w.actor.expected_head().expect("edited branch head");
        w.actor.history().undo(&head).unwrap();
        w.actor.branches().switch(MAIN).unwrap();
    }
}

#[test]
fn one_draft_keeps_all_four_families_across_review_rounds() {
    use super::super::fixture::{grant, EDITED_ELSEWHERE};
    use worth_query_host::GrantTarget;

    let w = World::new(&RamDisk::new(), "initial");
    let b = w.actor.branches();
    let [a, z] = EDITED_ELSEWHERE;
    for (label, scope) in [("a", a), ("z", z)] {
        grant(
            &w.home,
            (label, w.actor.principal()),
            OWNER,
            GrantTarget::Scope(scope),
        );
    }
    let ((moved, deleted), _) = w
        .actor
        .act::<Edit, _>(Run::Fresh, w.actor.principal(), None, |d| {
            Ok((
                d.insert(Key {
                    name: text("moving"),
                })?,
                d.insert(Key {
                    name: text("retiring"),
                })?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    let source = b.create("combined").unwrap();
    insert(&w.actor, MAIN, w.reports, b"local", Allow);
    insert(&w.actor, source, w.reports, b"remote", Deny);
    for (branch, name, scope) in [(source, "incoming", a), (MAIN, "local", z)] {
        b.switch(branch).unwrap();
        w.actor
            .act::<Edit, _>(Run::Fresh, w.billing.id(), None, |d| {
                d.set(w.billing, Key::NAME, text(name))?;
                d.move_scope(moved, scope)?;
                if branch == MAIN {
                    d.set(deleted, Key::NAME, text("kept"))
                } else {
                    d.delete(deleted)
                }
            })
            .and_then(Acted::executed)
            .unwrap();
    }
    let mut first = b.review(source).unwrap();
    let mut choices = first.clone();
    choices
        .choose(&first.field_conflicts()[0], Side::Source)
        .unwrap();
    choices
        .choose_edge(first.edge_conflicts().next().unwrap(), Side::Target)
        .unwrap();
    choices
        .choose_lifecycle(&first.lifecycle_conflicts()[0], Side::Target)
        .unwrap();
    assert!(first.derived_conflicts().is_empty());
    let second = choices.clone().refresh().unwrap().0;
    let chosen = choose(&second, Side::Source);
    let digest = chosen.clone().refresh().unwrap().0.digest();
    let saved = b.save_merge_review_choices(&chosen).unwrap();
    let resumed = b.resume_merge_review(source).unwrap().unwrap();
    for r in [&saved, &resumed] {
        assert_eq!(r.digest(), digest);
        assert_eq!(
            r.chosen(&r.field_conflicts()[0]).unwrap(),
            Some(Side::Source)
        );
        assert_eq!(
            r.chosen_edge(r.edge_conflicts().next().unwrap()).unwrap(),
            Some(Side::Target)
        );
        assert_eq!(
            r.chosen_lifecycle(&r.lifecycle_conflicts()[0]).unwrap(),
            Some(Side::Target)
        );
        assert_eq!(
            r.chosen_derived(&r.derived_conflicts()[0]).unwrap(),
            Some(DerivedChoice::SourceBeforeTarget)
        );
    }

    // Replaying the answers in memory must retain the three choices
    // that made the fourth question accessible.
    let structural = first.carry(&resumed).unwrap();
    assert!(structural.fields.is_empty());
    let mut next = first.clone().refresh().unwrap().0;
    assert_eq!(next.derived_conflicts().len(), 1);
    let complete = next.carry(&resumed).unwrap();
    assert!(complete.derived.is_empty());
    assert_eq!(next.clone().refresh().unwrap().0.digest(), digest);
}

#[test]
fn merge_review_keeps_the_receivers_derived_prerequisite() {
    use super::super::merge_review_drafts::carry_cases;

    for [prior, own, expected] in carry_cases("derivedCases") {
        let w = World::new(&RamDisk::new(), "incoming");
        w.disagree([b"local", b"remote"]);
        let branches = w.actor.branches();
        let old = w.review();
        let side = |code| {
            if code == 1 {
                Side::Target
            } else {
                Side::Source
            }
        };
        let mut receiver = choose(&old, side(own)).clone().refresh().unwrap().0;
        assert!(receiver.derived_conflicts().is_empty());
        let result = receiver.carry(&choose(&old, side(prior))).unwrap();
        assert!(result.derived.is_empty());
        branches
            .ref_transaction()
            .unwrap()
            .land(receiver.clone(), None)
            .unwrap();
        let action = w
            .actor
            .pin()
            .unwrap()
            .produced::<EffectivePolicy, _>(w.reports)
            .unwrap();
        assert_eq!(action, Some(if expected == 1 { Allow } else { Deny }));
    }
}
