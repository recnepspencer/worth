use super::*;
use worth_query_ops::OpsConflictReviewExt;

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
        .act(Run::fresh(w.actor.principal(), Edit {}), |d, _| {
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
            .act(Run::fresh(w.billing, Edit {}), |d, _| {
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
    let mut first = b
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let mut choices = first.clone_merge().unwrap();
    choices
        .resolve(
            first
                .conflicts()
                .iter()
                .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                .unwrap(),
            Side::Source,
        )
        .unwrap();
    choices
        .resolve(
            first
                .conflicts()
                .iter()
                .find(|c| {
                    matches!(
                        c,
                        worth_query_host::Conflict::Relation {
                            directions: None,
                            ..
                        }
                    )
                })
                .unwrap(),
            Side::Target,
        )
        .unwrap();
    choices
        .resolve(
            first
                .conflicts()
                .iter()
                .find(|c| matches!(c, worth_query_host::Conflict::Delete { .. }))
                .unwrap(),
            Side::Target,
        )
        .unwrap();
    assert!(first.conflicts().iter().all(|c| !matches!(
        c,
        worth_query_host::Conflict::Relation {
            directions: Some(_),
            ..
        }
    )));
    let second = {
        let mut _r = choices.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    };
    let chosen = choose(&second, Side::Source);
    let digest = {
        let mut _r = chosen.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    }
    .digest()
    .unwrap();
    let _ = b.save_merge_review_choices(&chosen).unwrap();
    let saved = b.resume_merge_review(source).unwrap().unwrap();
    let resumed = b.resume_merge_review(source).unwrap().unwrap();
    for r in [&saved, &resumed] {
        assert_eq!(r.digest().unwrap(), digest);
        assert_eq!(
            r.chosen(
                r.conflicts()
                    .iter()
                    .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                    .unwrap()
            )
            .unwrap(),
            Some(worth_query_host::Resolution::Side(Side::Source))
        );
        assert_eq!(
            r.chosen(
                r.conflicts()
                    .iter()
                    .find(|c| matches!(
                        c,
                        worth_query_host::Conflict::Relation {
                            directions: None,
                            ..
                        }
                    ))
                    .unwrap()
            )
            .unwrap(),
            Some(worth_query_host::Resolution::Side(Side::Target))
        );
        assert_eq!(
            r.chosen(
                r.conflicts()
                    .iter()
                    .find(|c| matches!(c, worth_query_host::Conflict::Delete { .. }))
                    .unwrap()
            )
            .unwrap(),
            Some(worth_query_host::Resolution::Side(Side::Target))
        );
        assert_eq!(
            r.chosen(
                r.conflicts()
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
    }

    // Replaying the answers in memory must retain the three choices
    // that made the fourth question accessible.
    let structural = first.carry_merge(&resumed).unwrap();
    assert!(structural.is_empty());
    let mut next = {
        let mut _r = first.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    };
    assert_eq!(
        next.conflicts()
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
    let complete = next.carry_merge(&resumed).unwrap();
    assert!(complete.is_empty());
    next.refresh().unwrap();
    assert_eq!(next.digest().unwrap(), digest);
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
        let mut receiver = choose(&old, side(own));
        receiver.refresh().unwrap();
        assert!(receiver.conflicts().iter().all(|c| !matches!(
            c,
            worth_query_host::Conflict::Relation {
                directions: Some(_),
                ..
            }
        )));
        let result = receiver.carry_merge(&choose(&old, side(prior))).unwrap();
        assert!(result.is_empty());
        branches
            .ref_transaction()
            .unwrap()
            .land(receiver.clone_merge().unwrap(), None)
            .unwrap();
        let action = w
            .actor
            .pin()
            .unwrap()
            .output::<EffectivePolicy>(w.reports)
            .unwrap();
        assert_eq!(action, Some(if expected == 1 { Allow } else { Deny }));
    }
}
