use super::*;
use worth_query_host::{Grant, GrantTarget, Rights};

#[test]
fn handles_and_answers_are_bound_to_the_review_reader_and_heads() {
    let w = World::new(&RamDisk::new(), "candidate");
    w.disagree([b"a", b"b"]);
    let review = w.review();
    let conflict = &review.derived_conflicts()[0];
    let mut choices = choose(&review, Side::Target);
    for other in [
        w.review(),
        w.other.branches().preview_merge(w.source, None).unwrap(),
    ] {
        assert_eq!(
            other
                .choose_derived(&mut other.resolutions(), conflict, Side::Source)
                .unwrap_err()
                .kind(),
            RefusalKind::Stale
        );
        assert_eq!(
            other
                .choose_derived(&mut choices, &other.derived_conflicts()[0], Side::Source)
                .unwrap_err()
                .kind(),
            RefusalKind::Stale
        );
        assert_eq!(
            other
                .with_candidate(&choices, |_| Ok(()))
                .unwrap_err()
                .kind(),
            RefusalKind::Stale
        );
    }
    assert_eq!(
        w.other
            .branches()
            .preview_merge(w.source, Some(&choices))
            .unwrap_err()
            .kind(),
        RefusalKind::Stale
    );
    assert_eq!(
        w.other
            .branches()
            .merge_branch(w.source, Some(&choices), None, None)
            .unwrap_err()
            .kind(),
        RefusalKind::Stale
    );
    insert(&w.actor, w.source, w.billing, b"c", Allow);
    assert_eq!(
        review
            .choose_derived(&mut choices, conflict, Side::Source)
            .unwrap_err()
            .kind(),
        RefusalKind::Stale
    );
    assert_eq!(
        w.actor
            .branches()
            .preview_merge(w.source, Some(&choices))
            .unwrap_err()
            .kind(),
        RefusalKind::Stale
    );
    assert_eq!(
        w.actor
            .branches()
            .merge_branch(w.source, Some(&choices), None, None)
            .unwrap_err()
            .kind(),
        RefusalKind::Stale
    );
}

pub(super) fn hide_reports(w: &World) {
    let g = w.home.governance();
    g.grant(&Grant::deny(
        g.grant_id(b"private"),
        w.other.principal(),
        Rights::of(&[Ability::Read]),
        GrantTarget::Entity(w.reports.id()),
    ))
    .unwrap();
}

#[test]
fn revocation_hides_saved_decisions_and_refuses_old_handles() {
    let w = World::new(&RamDisk::new(), "private");
    w.disagree([b"a", b"b"]);
    let branches = w.other.branches();
    let review = branches.preview_merge(w.source, None).unwrap();
    let choices = choose(&review, Side::Target);
    let digest = branches
        .preview_merge(w.source, Some(&choices))
        .unwrap()
        .digest();
    branches
        .save_merge_review_choices(w.source, &choices, digest)
        .unwrap();
    hide_reports(&w);
    assert!(branches.resume_merge_review(w.source).unwrap().is_none());
    assert!(review
        .choose_derived(
            &mut review.resolutions(),
            &review.derived_conflicts()[0],
            Side::Target
        )
        .is_err());
    assert!(review.with_candidate(&choices, |_| Ok(())).is_err());
    assert!(branches
        .merge_branch(w.source, Some(&choices), None, None)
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
        assert_eq!(w.review().derived_conflicts().len(), usize::from(hidden));
        hide_reports(&w);
        let branches = w.other.branches();
        let review = branches.preview_merge(w.source, None).unwrap();
        assert!(review.derived_conflicts().is_empty());
        let choices = review.resolutions();
        let seen = review
            .with_candidate(&choices, |p| {
                assert!(p.exists(visible)?);
                assert!(!p.exists(local)?);
                Ok((
                    p.produced::<EffectivePolicy, _>(w.billing)?,
                    p.produced::<EffectivePolicy, _>(w.reports)
                        .unwrap_err()
                        .kind(),
                ))
            })
            .unwrap();
        assert_eq!(seen.0, Some(Allow));
        let before = w.actor.pin().unwrap().commit();
        if hidden {
            assert!(branches.merge_branch(w.source, None, None, None).is_err());
            assert!(w
                .actor
                .branches()
                .merge_branch(w.source, None, None, None)
                .is_err());
            assert_eq!(w.actor.pin().unwrap().commit(), before);
        }
        format!(
            "{review:?} {choices:?} {seen:?} {:?} {:?} {:?}",
            review.landed(),
            review.landed_values(),
            review.landed_edges()
        )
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
        let review = branches.preview_merge(w.source, None).unwrap();
        assert!(review.derived_conflicts().is_empty());
        assert!(review
            .with_candidate(&review.resolutions(), |p| p
                .produced::<EffectivePolicy, _>(w.reports))
            .is_err());
        let result = branches.merge_branch(w.source, None, None, None);
        if action == Allow {
            result.unwrap();
        } else {
            assert!(
                matches!(result, Err(Error::ReleaseUnavailable)),
                "{result:?}"
            );
            assert_eq!(w.actor.pin().unwrap().commit(), before);
        }
    }
}

pub(super) fn hide_actions(w: &World) {
    let g = w.home.governance();
    g.grant(&Grant::deny(
        g.grant_id(b"private-actions"),
        w.other.principal(),
        Rights::of(&[Ability::ReadSensitive]),
        GrantTarget::Scope(super::super::fixture::SCOPE),
    ))
    .unwrap();
}

fn reapply_disputed_merge(hidden: bool) {
    let w = World::new(&RamDisk::new(), "incoming");
    let b = insert(&w.actor, w.source, w.reports, b"b", Deny);
    insert(&w.actor, MAIN, w.billing, b"other", Allow);
    let branches = w.actor.branches();
    branches.merge_branch(w.source, None, None, None).unwrap();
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
            matches!(result, Err(Error::ReleaseUnavailable)),
            "{result:?}"
        );
    } else {
        assert!(
            matches!(&result, Err(Error::Relational(e)) if matches!(**e,
            worth_relational::Error::MergeConflicts { conflicts: 1 })),
            "{result:?}"
        );
    }
    let pin = w.actor.pin().unwrap();
    assert_eq!(pin.commit(), before);
    assert!(!pin.exists(b).unwrap());
    assert_eq!(
        pin.produced::<EffectivePolicy, _>(w.reports).unwrap(),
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
        let g = w.home.governance();
        g.grant(&Grant::deny(
            g.grant_id(b"approve-only"),
            w.other.principal(),
            Rights::of(&[Ability::Merge]),
            GrantTarget::Branch(MAIN),
        ))
        .unwrap();
        let review = w.other.branches().preview_merge(fork, None).unwrap();
        assert!(review.derived_conflicts().is_empty());
        assert!(review.conflicts().is_empty());
        let withheld = review
            .with_candidate(&review.resolutions(), |p| {
                assert!(p.exists(visible)?);
                Ok(p.produced::<EffectivePolicy, _>(w.reports)
                    .unwrap_err()
                    .kind())
            })
            .unwrap();
        let before = w.actor.pin().unwrap().commit();
        let result = w.actor.branches().merge_branch(fork, None, None, None);
        if disagree {
            assert!(
                matches!(&result, Err(Error::Relational(e)) if matches!(**e, worth_relational::Error::MergeConflicts { conflicts: 1 })),
                "{result:?}"
            );
            assert_eq!(w.actor.pin().unwrap().commit(), before);
        } else {
            result.unwrap();
        }
        (
            withheld,
            review.readiness().clone(),
            review.landed().unwrap().to_vec(),
            review.landed_values().unwrap().to_vec(),
            review.landed_edges().unwrap().to_vec(),
        )
    };
    for hide in [hide_actions, hide_reports] {
        assert_eq!(observe(false, hide), observe(true, hide));
    }
}
