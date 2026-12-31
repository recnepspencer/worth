use super::*;
use worth_query_decl::Rights;
use worth_query_host::{Grant, GrantTarget};
use worth_query_ops::{OpsReadExt, OpsSessionBranchesExt};

#[test]
fn handles_and_answers_are_bound_to_the_review_reader_and_heads() {
    let w = World::new(&RamDisk::new(), "candidate");
    w.disagree([b"a", b"b"]);
    let review = w.review();
    let conflict = review
        .conflicts()
        .iter()
        .find(|c| {
            matches!(
                c,
                worth_query_host::Conflict::Relation {
                    directions: Some(_),
                    ..
                }
            )
        })
        .unwrap();
    let mut choices = choose(&review, Side::Target);
    for other in [
        w.review(),
        w.other
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(w.source))
            .unwrap(),
    ] {
        assert_eq!(
            other
                .clone_merge()
                .unwrap()
                .resolve(conflict, Side::Source)
                .unwrap_err()
                .kind(),
            RefusalKind::Stale
        );
    }

    assert_eq!(
        w.other
            .branches()
            .ref_transaction()
            .unwrap()
            .land(choices.clone_merge().unwrap(), None)
            .unwrap_err()
            .kind(),
        RefusalKind::Stale
    );
    insert(&w.actor, w.source, w.billing, b"c", Allow);
    assert_eq!(
        choices.resolve(conflict, Side::Source).unwrap_err().kind(),
        RefusalKind::Stale
    );

    assert_eq!(
        w.actor
            .branches()
            .ref_transaction()
            .unwrap()
            .land(choices.clone_merge().unwrap(), None)
            .unwrap_err()
            .kind(),
        RefusalKind::Stale
    );
}

pub(super) fn hide_reports(w: &World) {
    w.home
        .govern(|tx| {
            tx.grant(&Grant::deny(
                worth_query_host::grant_named(b"private"),
                w.other.principal(),
                Rights::of(&[Ability::Read]),
                GrantTarget::Entity(w.reports.id()),
            ))
        })
        .unwrap();
}

#[test]
fn revocation_hides_saved_decisions_and_refuses_old_handles() {
    let w = World::new(&RamDisk::new(), "private");
    w.disagree([b"a", b"b"]);
    let branches = w.other.branches();
    let review = branches
        .review(worth_query_host::ReviewTarget::Merge(w.source))
        .unwrap();
    let choices = choose(&review, Side::Target);
    let _ = branches.save_merge_review_choices(&choices).unwrap();
    hide_reports(&w);
    assert!(branches.resume_merge_review(w.source).unwrap().is_none());
    assert!(review
        .clone_merge()
        .unwrap()
        .resolve(
            review
                .conflicts()
                .iter()
                .find(|c| matches!(
                    c,
                    worth_query_host::Conflict::Relation {
                        directions: Some(_),
                        ..
                    }
                ))
                .unwrap(),
            Side::Target
        )
        .is_err());
    assert!(choices.with_candidate(|_| Ok(())).is_err());
    assert!(branches
        .ref_transaction()
        .unwrap()
        .land(choices.clone_merge().unwrap(), None)
        .is_err());
}

#[test]
fn withheld_and_absent_inputs_have_identical_disclosed_candidates_and_diagnostics() {
    let observe = |hidden| {
        let w = World::new(&RamDisk::new(), "incoming");
        let local = insert(&w.actor, MAIN, w.reports, b"a", Allow);
        let visible = insert(&w.actor, w.source, w.billing, b"shared", Allow);
        if hidden {
            insert(&w.actor, w.source, w.reports, b"b", Deny);
        }
        assert_eq!(
            w.review()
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
            usize::from(hidden)
        );
        hide_reports(&w);
        let branches = w.other.branches();
        let before_pin = w.other.pin().unwrap();
        let review = branches
            .review(worth_query_host::ReviewTarget::Merge(w.source))
            .unwrap();
        assert!(review.conflicts().iter().all(|c| !matches!(
            c,
            worth_query_host::Conflict::Relation {
                directions: Some(_),
                ..
            }
        )));
        let choices = review.clone_merge().unwrap();
        let seen = choices
            .with_candidate(|p| {
                assert!(p.exists(visible)?);
                assert!(!p.exists(local)?);
                Ok((
                    p.output::<EffectivePolicy>(w.billing)?,
                    p.output::<EffectivePolicy>(w.reports).unwrap_err().kind(),
                    p.diff_from(&before_pin)?,
                    p.edge_diff_from(&before_pin)?,
                ))
            })
            .unwrap();
        assert_eq!(seen.0, Some(Allow));
        let before = w.actor.pin().unwrap().commit();
        if hidden {
            assert!(branches.merge_branch(w.source, None, None).is_err());
            assert!(w
                .actor
                .branches()
                .merge_branch(w.source, None, None)
                .is_err());
            assert_eq!(w.actor.pin().unwrap().commit(), before);
        }
        format!("{review:?} {choices:?} {seen:?}")
    };
    assert_eq!(observe(true), observe(false));
}

#[test]
fn a_blind_merger_can_land_agreement_but_cannot_skip_a_private_decision() {
    for action in [Allow, Deny] {
        let w = World::new(&RamDisk::new(), "confidential");
        insert(&w.actor, MAIN, w.reports, b"local", Allow);
        insert(&w.actor, w.source, w.reports, b"remote", action);
        hide_actions(&w);
        let branches = w.other.branches();
        let before = w.actor.pin().unwrap().commit();
        let review = branches
            .review(worth_query_host::ReviewTarget::Merge(w.source))
            .unwrap();
        assert!(review.conflicts().iter().all(|c| !matches!(
            c,
            worth_query_host::Conflict::Relation {
                directions: Some(_),
                ..
            }
        )));
        assert!(review
            .with_candidate(|p| p.output::<EffectivePolicy>(w.reports))
            .is_err());
        let result = branches.merge_branch(w.source, None, None);
        if action == Allow {
            result.unwrap();
        } else {
            assert!(
                matches!(result, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
                "{result:?}"
            );
            assert_eq!(w.actor.pin().unwrap().commit(), before);
        }
    }
}

pub(super) fn hide_actions(w: &World) {
    w.home
        .govern(|tx| {
            tx.grant(&Grant::deny(
                worth_query_host::grant_named(b"private-actions"),
                w.other.principal(),
                Rights::of(&[Ability::ReadSensitive]),
                GrantTarget::Scope(super::super::fixture::SCOPE),
            ))
        })
        .unwrap();
}

fn reapply_disputed_merge(hidden: bool) {
    let w = World::new(&RamDisk::new(), "incoming");
    let b = insert(&w.actor, w.source, w.reports, b"b", Deny);
    insert(&w.actor, MAIN, w.billing, b"other", Allow);
    let branches = w.actor.branches();
    branches.merge_branch(w.source, None, None).unwrap();
    let merged = w.actor.pin().unwrap().commit();
    assert!(w.actor.pin().unwrap().exists(b).unwrap());
    branches.revert_commit(merged).unwrap();
    insert(&w.actor, MAIN, w.reports, b"a", Allow);
    if hidden {
        hide_actions(&w);
    }
    let before = w.actor.pin().unwrap().commit();
    let result = w.other.branches().reapply_undone_merge(merged);
    if hidden {
        assert!(
            matches!(result, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
            "{result:?}"
        );
    } else {
        assert!(
            matches!(&result, Err(__e) if __e.code() == "REL_MERGE_CONFLICTS"),
            "{result:?}"
        );
    }
    let pin = w.actor.pin().unwrap();
    assert_eq!(pin.commit(), before);
    assert!(!pin.exists(b).unwrap());
    assert_eq!(
        pin.output::<EffectivePolicy>(w.reports).unwrap(),
        Some(Allow)
    );
}

#[test]
fn reapplying_a_reverted_merge_refuses_a_new_policy_dispute() {
    reapply_disputed_merge(false);
}

#[test]
fn reapplying_a_reverted_merge_withholds_a_private_policy_dispute() {
    reapply_disputed_merge(true);
}

#[test]
fn a_hidden_shared_dispute_and_agreement_give_the_same_approval_preview() {
    let observe = |disagree, hide: fn(&World)| {
        let w = World::new(&RamDisk::new(), "initial");
        let fork = contributions::activate_against_edit(&w, disagree);
        let visible = insert(&w.actor, fork, w.billing, b"shared", Allow);
        hide(&w);
        w.home
            .govern(|tx| {
                tx.grant(&Grant::deny(
                    worth_query_host::grant_named(b"approve-only"),
                    w.other.principal(),
                    Rights::of(&[Ability::Merge]),
                    GrantTarget::Branch(MAIN),
                ))
            })
            .unwrap();
        let before_pin = w.other.pin().unwrap();
        let review = w
            .other
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(fork))
            .unwrap();
        assert!(review.conflicts().iter().all(|c| !matches!(
            c,
            worth_query_host::Conflict::Relation {
                directions: Some(_),
                ..
            }
        )));
        assert!(review.conflicts().is_empty());
        let (withheld, rows, edges) = review
            .with_candidate(|p| {
                assert!(p.exists(visible)?);
                Ok((
                    p.output::<EffectivePolicy>(w.reports).unwrap_err().kind(),
                    p.diff_from(&before_pin)?,
                    p.edge_diff_from(&before_pin)?,
                ))
            })
            .unwrap();
        let before = w.actor.pin().unwrap().commit();
        let result = w.actor.branches().merge_branch(fork, None, None);
        if disagree {
            assert!(
                matches!(&result, Err(__e) if __e.code() == "REL_MERGE_CONFLICTS"),
                "{result:?}"
            );
            assert_eq!(w.actor.pin().unwrap().commit(), before);
        } else {
            result.unwrap();
        }
        (
            withheld,
            review.readiness().unwrap().is_ready(),
            rows,
            edges,
        )
    };
    for hide in [hide_actions, hide_reports] {
        assert_eq!(observe(false, hide), observe(true, hide));
    }
}
