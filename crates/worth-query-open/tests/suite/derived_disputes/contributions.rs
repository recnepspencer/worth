//! A dispute is new when neither input answer reported that pair.
use super::*;
use worth_query_ops::OpsSessionBranchesExt;

fn deny(w: &World, rule: RuleId) {
    w.actor
        .act(Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![PolicyOp::SetRuleAction {
                rule,
                action: Deny,
            }])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
}

#[test]
fn editing_a_shared_rule_against_an_insert_requires_a_direction_in_either_merge_order() {
    for reverse in [false, true] {
        let w = World::new(&RamDisk::new(), "initial");
        let a = insert(&w.actor, MAIN, w.reports, b"a", Allow);
        let branches = w.actor.branches();
        let fork = branches.create("rules").unwrap();
        deny(&w, a);
        let b = insert(&w.actor, fork, w.reports, b"b", Allow);
        let (source, side) = if reverse {
            branches.switch(fork).unwrap();
            (MAIN, Side::Source)
        } else {
            (fork, Side::Target)
        };
        let before = w.actor.pin().unwrap().commit();
        let result = branches.merge_branch(source, None, None);
        assert!(
            matches!(&result, Err(__e) if __e.code() == "REL_MERGE_CONFLICTS"),
            "{result:?}"
        );
        assert_eq!(w.actor.pin().unwrap().commit(), before);
        let review = branches
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap();
        let choices = choose(&review, side);
        assert_eq!(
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
                .unwrap()
                .alternative::<Precedes>(side),
            Some((a, b))
        );
        branches
            .ref_transaction()
            .unwrap()
            .land(choices.clone_merge().unwrap(), None)
            .unwrap();
        let pin = w.actor.pin().unwrap();
        assert!(pin.exists(b).unwrap());
        assert_eq!(
            pin.output::<EffectivePolicy>(w.reports).unwrap(),
            Some(Deny)
        );
    }
}

// Both rules stand on both heads. Only the fork activates b.
// Neither input reports a dispute, even when the target edits a.
pub(super) fn activate_against_edit(w: &World, disagree: bool) -> BranchId {
    let a = insert(&w.actor, MAIN, w.reports, b"a", Allow);
    let b = insert(&w.actor, MAIN, w.reports, b"b", Allow);
    w.actor
        .act(Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![PolicyOp::UnrelateApplies {
                rule: b,
                key: w.reports,
            }])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    let branches = w.actor.branches();
    let fork = branches.create("activate").unwrap();
    // Keep the heads divergent even in the agreeing world.
    insert(&w.actor, MAIN, w.billing, b"local", Allow);
    if disagree {
        deny(w, a);
    }
    branches.switch(fork).unwrap();
    w.actor
        .act(Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![PolicyOp::RelateApplies {
                rule: b,
                key: w.reports,
            }])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        w.actor
            .pin()
            .unwrap()
            .output::<EffectivePolicy>(w.reports)
            .unwrap(),
        Some(Allow)
    );
    branches.switch(MAIN).unwrap();
    fork
}

#[test]
fn a_new_dispute_between_shared_rules_requires_a_direction() {
    let w = World::new(&RamDisk::new(), "initial");
    let fork = activate_against_edit(&w, true);
    let branches = w.actor.branches();
    let review = branches
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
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
        1
    );
    assert!(!review.conflicts().is_empty());
    assert_eq!(
        review
            .with_candidate(|p| p.output::<EffectivePolicy>(w.reports))
            .unwrap(),
        Some(Ambiguous)
    );
    let before = w.actor.pin().unwrap().commit();
    let result = branches.merge_branch(fork, None, None);
    assert!(
        matches!(&result, Err(__e) if __e.code() == "REL_MERGE_CONFLICTS"),
        "{result:?}"
    );
    assert_eq!(w.actor.pin().unwrap().commit(), before);
}

#[test]
fn pairs_already_reported_on_either_input_stay_out_of_the_merge_review() {
    let w = World::new(&RamDisk::new(), "initial");
    insert(&w.actor, MAIN, w.reports, b"a", Allow);
    let branches = w.actor.branches();
    let fork = branches.create("rules").unwrap();
    insert(&w.actor, MAIN, w.reports, b"b", Deny);
    insert(&w.actor, fork, w.reports, b"c", Deny);
    for branch in [MAIN, fork] {
        assert_eq!(
            w.actor
                .pin_at(worth_query_host::PinTarget::Branch(branch))
                .unwrap()
                .output::<EffectivePolicy>(w.reports)
                .unwrap(),
            Some(Ambiguous)
        );
    }
    let review = branches
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    assert!(review.conflicts().iter().all(|c| !matches!(
        c,
        worth_query_host::Conflict::Relation {
            directions: Some(_),
            ..
        }
    )));
    branches
        .merge_branch(fork, Some(review.digest().unwrap()), None)
        .unwrap();
}

#[test]
fn reapplication_recognizes_a_pair_reported_by_the_original_source_before_it_moved() {
    let w = World::new(&RamDisk::new(), "incoming");
    insert(&w.actor, w.source, w.reports, b"a", Allow);
    let b = insert(&w.actor, w.source, w.reports, b"b", Deny);
    insert(&w.actor, MAIN, w.billing, b"other", Allow);
    let branches = w.actor.branches();
    branches.merge_branch(w.source, None, None).unwrap();
    let merged = w.actor.pin().unwrap().commit();
    branches.revert_commit(merged).unwrap();

    branches.switch(w.source).unwrap();
    w.actor
        .act(Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![PolicyOp::SetRuleAction {
                rule: b,
                action: Allow,
            }])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        w.actor
            .pin()
            .unwrap()
            .output::<EffectivePolicy>(w.reports)
            .unwrap(),
        Some(Allow)
    );
    branches.switch(MAIN).unwrap();
    branches.reapply_undone_merge(merged).unwrap();
    assert_eq!(
        w.actor
            .pin()
            .unwrap()
            .output::<EffectivePolicy>(w.reports)
            .unwrap(),
        Some(Ambiguous)
    );
}

fn rename_reports(w: &World, name: &str) {
    w.actor
        .act(Run::fresh(Edit {
            ops: worth_query_decl::BoundedVec::new(vec![PolicyOp::SetKeyName {
                key: w.reports,
                name: text(name),
            }])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
}

fn reopen(w: World, disk: &RamDisk) -> Home<Policies> {
    worth_query_ops::OpsHome::new(&w.home).checkpoint().unwrap();
    drop((w.actor, w.other));
    w.home.close().unwrap();
    drop(w.home);
    open(disk)
}

#[test]
fn reapply_undone_merge_reports_an_unreadable_original_dispute() {
    use worth_query_open::Media;
    let disk = RamDisk::new();
    let w = World::new(&disk, "initial");
    let branches = w.actor.branches();
    rename_reports(&w, &"x".repeat(16384));
    let source = branches.create("incoming").unwrap();
    rename_reports(&w, "local");
    // Preserve both pre-merge heads so preview and landing compare the same history.
    let target = branches.create("target").unwrap();
    insert(&w.actor, source, w.reports, b"a", Allow);
    insert(&w.actor, source, w.reports, b"b", Deny);
    branches.switch(source).unwrap();
    let frozen = branches.create("frozen").unwrap();
    branches.switch(MAIN).unwrap();
    branches.merge_branch(source, None, None).unwrap();
    let merged = w.actor.pin().unwrap().commit();
    branches.revert_commit(merged).unwrap();
    branches.switch(source).unwrap();
    rename_reports(&w, "moved");
    branches.switch(MAIN).unwrap();
    let actor = w.actor.principal();
    super::authority::hide_actions(&w);
    let other = w.other.principal();
    let home = reopen(w, &disk);
    let session = home.session(actor).unwrap();
    let segment = "blobs/segments/0000000000000001.seg";
    let bytes = disk.contents(segment).unwrap();
    let media = RamMedia::new(&disk);
    media.remove(segment).unwrap();
    let restricted = home.session(other).unwrap();
    restricted.branches().switch(target).unwrap();
    let review = restricted
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(frozen))
        .unwrap();
    assert!(review.conflicts().iter().all(|c| !matches!(
        c,
        worth_query_host::Conflict::Relation {
            directions: Some(_),
            ..
        }
    )));
    let result = restricted.branches().merge_branch(frozen, None, None);
    assert!(
        matches!(result, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
        "{result:?}"
    );
    restricted.branches().switch(MAIN).unwrap();
    let result = restricted.branches().reapply_undone_merge(merged);
    assert!(
        matches!(result, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
        "{result:?}"
    );
    session.branches().switch(target).unwrap();
    let result = session
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(frozen));
    assert!(
        matches!(result, Err(ref e) if e.code().starts_with("STORE_")),
        "{result:?}"
    );
    let result = session.branches().merge_branch(frozen, None, None);
    assert!(
        matches!(result, Err(ref e) if e.code().starts_with("STORE_")),
        "{result:?}"
    );
    session.branches().switch(MAIN).unwrap();
    let result = session.branches().reapply_undone_merge(merged);
    assert!(
        matches!(result, Err(ref e) if e.code().starts_with("STORE_")),
        "{result:?}"
    );
    media.append(segment, &bytes).unwrap();
    session.branches().reapply_undone_merge(merged).unwrap();
}

#[test]
fn saved_choices_report_only_their_own_unreadable_history() {
    use worth_query_open::Media;
    let disk = RamDisk::new();
    let w = World::new(&disk, "initial");
    let branches = w.actor.branches();
    rename_reports(&w, &"x".repeat(16384));
    let source = branches.create("incoming").unwrap();
    rename_reports(&w, "local");
    for key in [w.reports, w.billing] {
        insert(&w.actor, MAIN, key, b"a", Allow);
        insert(&w.actor, source, key, b"b", Deny);
    }
    branches.switch(source).unwrap();
    let frozen = branches.create("frozen").unwrap();
    rename_reports(&w, "moved");
    branches.switch(MAIN).unwrap();
    super::authority::hide_reports(&w);
    let actor = w.actor.principal();
    let other = w.other.principal();
    let review = branches
        .review(worth_query_host::ReviewTarget::Merge(frozen))
        .unwrap();
    let mut choices = review.clone_merge().unwrap();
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
    for dispute in review.conflicts().iter().filter(|c| {
        matches!(
            c,
            worth_query_host::Conflict::Relation {
                directions: Some(_),
                ..
            }
        )
    }) {
        choices.resolve(dispute, Side::Target).unwrap();
    }
    drop(review);
    let visible = choose(
        &w.other
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(frozen))
            .unwrap(),
        Side::Target,
    );
    let home = reopen(w, &disk);
    let session = home.session(actor).unwrap();
    let restricted = home.session(other).unwrap();
    let segment = "blobs/segments/0000000000000001.seg";
    let bytes = disk.contents(segment).unwrap();
    let media = RamMedia::new(&disk);
    media.remove(segment).unwrap();
    restricted
        .branches()
        .readiness_for(&visible, other)
        .unwrap();

    let result = restricted
        .branches()
        .ref_transaction()
        .unwrap()
        .land(visible.clone_merge().unwrap(), None);
    assert!(
        matches!(result, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{result:?}"
    );
    let branches = session.branches();
    let preview = branches.readiness_for(&choices, actor);
    let landing = branches
        .ref_transaction()
        .unwrap()
        .land(choices.clone_merge().unwrap(), None);
    assert!(
        matches!(preview, Err(ref e) if e.code().starts_with("STORE_"))
            && matches!(landing, Err(ref e) if e.code().starts_with("STORE_")),
        "{preview:?} {landing:?}"
    );
    media.append(segment, &bytes).unwrap();
    branches
        .ref_transaction()
        .unwrap()
        .land(choices.clone_merge().unwrap(), None)
        .unwrap();
}
