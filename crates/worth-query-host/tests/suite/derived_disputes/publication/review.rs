use super::*;

#[test]
fn one_draft_keeps_all_four_families_across_review_rounds() {
    use super::super::super::fixture::{grant, EDITED_ELSEWHERE};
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
    use super::super::super::merge_review_drafts::carry_cases;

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
            .produced::<EffectivePolicy>(w.reports)
            .unwrap();
        assert_eq!(action, Some(if expected == 1 { Allow } else { Deny }));
    }
}
