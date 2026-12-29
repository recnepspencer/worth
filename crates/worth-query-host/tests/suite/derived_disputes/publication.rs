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
    let target = branches.preview_merge(w.source, Some(&ours)).unwrap();
    let source = branches.preview_merge(w.source, Some(&theirs)).unwrap();
    let vote = w.other.branches().approve(target.proposal()).unwrap();
    let digest = Some(source.digest());
    assert_eq!(
        branches
            .merge_branch(w.source, Some(&theirs), digest, Some(&vote))
            .unwrap_err()
            .kind(),
        RefusalKind::Stale
    );
    assert!(
        matches!(branches.merge_branch(w.source, Some(&theirs), digest, None),
        Err(Error::Authz(e)) if matches!(*e, worth_authz::Error::QuorumUnmet { .. }))
    );
    let fresh = w.other.branches().approve(source.proposal()).unwrap();
    branches
        .merge_branch(w.source, Some(&theirs), digest, Some(&fresh))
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
        let digest = branches
            .preview_merge(source, Some(&choices))
            .unwrap()
            .digest();
        let saved = branches
            .save_merge_review_choices(source, &choices, digest)
            .unwrap();
        assert_eq!(
            saved
                .chosen_derived(&saved.resolutions(), &saved.derived_conflicts()[0])
                .unwrap(),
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
        let (resumed, saved) = (draft.resolutions(), draft.digest());
        assert_eq!(saved, digest);
        assert_eq!(
            draft
                .chosen_derived(&resumed, &draft.derived_conflicts()[0])
                .unwrap(),
            Some(side.into())
        );
        let ready = branches.preview_merge(source, Some(&resumed)).unwrap();
        assert_eq!(ready.digest(), digest);
        assert!(ready.derived_conflicts().is_empty());
        branches
            .merge_branch(source, Some(&resumed), Some(saved), None)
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
            let review = w.actor.branches().preview_merge(source, None).unwrap();
            assert_eq!(
                review
                    .with_candidate(&review.resolutions(), |p| p
                        .produced::<EffectivePolicy, _>(w.reports))
                    .unwrap(),
                Some(Ambiguous)
            );
            for (side, expected) in [Side::Target, Side::Source].into_iter().zip(actions) {
                let choices = choose(&review, side);
                assert_eq!(
                    review
                        .with_candidate(&choices, |p| p.produced::<EffectivePolicy, _>(w.reports))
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
    let mut partial = review.resolutions();
    review
        .choose_derived(&mut partial, reports, Side::Target)
        .unwrap();
    let digest = branches
        .preview_merge(w.source, Some(&partial))
        .unwrap()
        .digest();
    branches
        .save_merge_review_choices(w.source, &partial, digest)
        .unwrap();
    let draft = branches.resume_merge_review(w.source).unwrap().unwrap();
    let (saved, expected) = (draft.resolutions(), draft.digest());
    assert_eq!(digest, expected);
    let next = branches.preview_merge(w.source, Some(&saved)).unwrap();
    assert_eq!(next.derived_conflicts().len(), 1);
    assert_eq!(next.derived_conflicts()[0].subject(), w.billing.id());
    assert!(
        matches!(branches.merge_branch(w.source, Some(&saved), Some(expected), None),
        Err(Error::Relational(e)) if matches!(*e, worth_relational::Error::MergeConflicts { conflicts: 1 }))
    );
    let complete = choose(&next, Side::Source);
    let ready = branches.preview_merge(w.source, Some(&complete)).unwrap();
    assert!(ready.derived_conflicts().is_empty());
    let governance = w.home.governance();
    governance
        .protect(MAIN, BranchProtection::open().forbid_merge_into())
        .unwrap();
    assert!(branches
        .merge_branch(w.source, Some(&complete), None, None)
        .is_err());
    assert_eq!(w.actor.pin().unwrap().commit(), before);
    governance.protect(MAIN, BranchProtection::open()).unwrap();
    branches
        .merge_branch(w.source, Some(&complete), Some(ready.digest()), None)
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
    let same = w.review();
    let carried = same.carry(&before, &choices).unwrap();
    assert!(carried.reopened.derived.is_empty());
    assert_eq!(
        same.chosen_derived(&carried.choices, &same.derived_conflicts()[0])
            .unwrap(),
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
        let now = w.review();
        let mut carried = now.carry(&before, &choices).unwrap();
        assert_eq!(carried.reopened.derived.len(), 1);
        let reopened = &carried.reopened.derived[0];
        assert_eq!(
            reopened.alternative::<Precedes>(Side::Source),
            Some((remote, local))
        );
        assert_eq!(
            now.chosen_derived(&carried.choices, reopened).unwrap(),
            None
        );
        now.choose_derived(&mut carried.choices, reopened, Side::Target)
            .unwrap();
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
    let first = b.preview_merge(source, None).unwrap();
    let mut choices = first.resolutions();
    first
        .choose(&mut choices, &first.field_conflicts()[0], Side::Source)
        .unwrap();
    first
        .choose_edge(
            &mut choices,
            first.edge_conflicts().next().unwrap(),
            Side::Target,
        )
        .unwrap();
    first
        .choose_lifecycle(&mut choices, &first.lifecycle_conflicts()[0], Side::Target)
        .unwrap();
    assert!(first.derived_conflicts().is_empty());
    let second = b.preview_merge(source, Some(&choices)).unwrap();
    let chosen = choose(&second, Side::Source);
    let digest = b.preview_merge(source, Some(&chosen)).unwrap().digest();
    let saved = b
        .save_merge_review_choices(source, &chosen, digest)
        .unwrap();
    let resumed = b.resume_merge_review(source).unwrap().unwrap();
    for r in [&saved, &resumed] {
        let choices = r.resolutions();
        assert_eq!(r.digest(), digest);
        assert_eq!(
            r.chosen(&choices, &r.field_conflicts()[0]).unwrap(),
            Some(Side::Source)
        );
        assert_eq!(
            r.chosen_edge(&choices, r.edge_conflicts().next().unwrap())
                .unwrap(),
            Some(Side::Target)
        );
        assert_eq!(
            r.chosen_lifecycle(&choices, &r.lifecycle_conflicts()[0])
                .unwrap(),
            Some(Side::Target)
        );
        assert_eq!(
            r.chosen_derived(&choices, &r.derived_conflicts()[0])
                .unwrap(),
            Some(DerivedChoice::SourceBeforeTarget)
        );
    }

    // Replaying the answers in memory must retain the three choices
    // that made the fourth question accessible.
    let structural = first.carry(&resumed, &resumed.resolutions()).unwrap();
    let next = b.preview_merge(source, Some(&structural.choices)).unwrap();
    assert_eq!(next.derived_conflicts().len(), 1);
    let complete = next.carry(&resumed, &resumed.resolutions()).unwrap();
    assert!(complete.reopened.derived.is_empty());
    assert_eq!(
        b.preview_merge(source, Some(&complete.choices))
            .unwrap()
            .digest(),
        digest
    );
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
        let receiver = branches
            .preview_merge(w.source, Some(&choose(&old, side(own))))
            .unwrap();
        assert!(receiver.derived_conflicts().is_empty());
        let result = receiver.carry(&old, &choose(&old, side(prior))).unwrap();
        assert!(result.reopened.derived.is_empty());
        branches
            .merge_branch(
                w.source,
                Some(&result.choices),
                Some(receiver.digest()),
                None,
            )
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
