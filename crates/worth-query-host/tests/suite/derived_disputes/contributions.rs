//! A dispute is new when neither input answer reported that pair.
use super::*;

fn deny(w: &World, rule: RuleId) {
    w.actor
        .act::<Edit, _>(Run::Fresh, rule.id(), None, |d| {
            d.set(rule, Rule::ACTION, Deny)
        })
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
        let result = branches.merge_branch(source, None, None, None);
        assert!(
            matches!(&result, Err(Error::Relational(e)) if matches!(**e,
            worth_relational::Error::MergeConflicts { conflicts: 1 })),
            "{result:?}"
        );
        assert_eq!(w.actor.pin().unwrap().commit(), before);
        let review = branches.preview_merge(source, None).unwrap();
        let choices = choose(&review, side);
        assert_eq!(
            review.derived_conflicts()[0].alternative::<Precedes>(side),
            Some((a, b))
        );
        let digest = branches
            .preview_merge(source, Some(&choices))
            .unwrap()
            .digest();
        branches
            .merge_branch(source, Some(&choices), Some(digest), None)
            .unwrap();
        let pin = w.actor.pin().unwrap();
        assert!(pin.exists(b).unwrap());
        assert_eq!(
            pin.produced::<EffectivePolicy, _>(w.reports).unwrap(),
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
        .act::<Edit, _>(Run::Fresh, b.id(), None, |d| {
            d.unrelate::<Applies>(b, w.reports)
        })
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
        .act::<Edit, _>(Run::Fresh, b.id(), None, |d| {
            d.relate::<Applies>(b, w.reports)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        w.actor
            .pin()
            .unwrap()
            .produced::<EffectivePolicy, _>(w.reports)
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
    let review = branches.preview_merge(fork, None).unwrap();
    assert_eq!(review.derived_conflicts().len(), 1);
    assert!(review.landed().is_none());
    assert!(review.landed_values().is_none());
    assert!(review.landed_edges().is_none());
    assert_eq!(
        review
            .with_candidate(&review.resolutions(), |p| p
                .produced::<EffectivePolicy, _>(w.reports))
            .unwrap(),
        Some(Ambiguous)
    );
    let before = w.actor.pin().unwrap().commit();
    let result = branches.merge_branch(fork, None, None, None);
    assert!(
        matches!(&result, Err(Error::Relational(e)) if matches!(**e, worth_relational::Error::MergeConflicts { conflicts: 1 })),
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
                .pin_branch(branch)
                .unwrap()
                .produced::<EffectivePolicy, _>(w.reports)
                .unwrap(),
            Some(Ambiguous)
        );
    }
    let review = branches.preview_merge(fork, None).unwrap();
    assert!(review.derived_conflicts().is_empty());
    branches
        .merge_branch(fork, None, Some(review.digest()), None)
        .unwrap();
}

#[test]
fn reapplication_recognizes_a_pair_reported_by_the_original_source_before_it_moved() {
    let w = World::new(&RamDisk::new(), "incoming");
    insert(&w.actor, w.source, w.reports, b"a", Allow);
    let b = insert(&w.actor, w.source, w.reports, b"b", Deny);
    insert(&w.actor, MAIN, w.billing, b"other", Allow);
    let branches = w.actor.branches();
    branches.merge_branch(w.source, None, None, None).unwrap();
    let merged = w.actor.pin().unwrap().commit();
    branches.revert_commit(merged).unwrap();

    branches.switch(w.source).unwrap();
    w.actor
        .act::<Edit, _>(Run::Fresh, b.id(), None, |d| d.set(b, Rule::ACTION, Allow))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        w.actor
            .pin()
            .unwrap()
            .produced::<EffectivePolicy, _>(w.reports)
            .unwrap(),
        Some(Allow)
    );
    branches.switch(MAIN).unwrap();
    branches.reapply_undone_merge(merged).unwrap();
    assert_eq!(
        w.actor
            .pin()
            .unwrap()
            .produced::<EffectivePolicy, _>(w.reports)
            .unwrap(),
        Some(Ambiguous)
    );
}

fn rename_reports(w: &World, name: &str) {
    w.actor
        .act::<Edit, _>(Run::Fresh, w.reports.id(), None, |d| {
            d.set(w.reports, Key::NAME, text(name))
        })
        .and_then(Acted::executed)
        .unwrap();
}

fn reopen(w: World, disk: &RamDisk) -> Home<Policies> {
    w.home.checkpoint().unwrap();
    drop((w.actor, w.other));
    w.home.close().unwrap();
    drop(w.home);
    open(disk)
}

#[test]
fn reapply_undone_merge_reports_an_unreadable_original_dispute() {
    use worth_query_host::Media;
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
    branches.merge_branch(source, None, None, None).unwrap();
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
    let review = restricted.branches().preview_merge(frozen, None).unwrap();
    assert!(review.derived_conflicts().is_empty());
    let result = restricted.branches().merge_branch(frozen, None, None, None);
    assert!(
        matches!(result, Err(Error::ReleaseUnavailable)),
        "{result:?}"
    );
    restricted.branches().switch(MAIN).unwrap();
    let result = restricted.branches().reapply_undone_merge(merged);
    assert!(
        matches!(result, Err(Error::ReleaseUnavailable)),
        "{result:?}"
    );
    session.branches().switch(target).unwrap();
    let result = session.branches().preview_merge(frozen, None);
    assert!(matches!(result, Err(Error::Store(_))), "{result:?}");
    let result = session.branches().merge_branch(frozen, None, None, None);
    assert!(matches!(result, Err(Error::Store(_))), "{result:?}");
    session.branches().switch(MAIN).unwrap();
    let result = session.branches().reapply_undone_merge(merged);
    assert!(matches!(result, Err(Error::Store(_))), "{result:?}");
    media.append(segment, &bytes).unwrap();
    session.branches().reapply_undone_merge(merged).unwrap();
}

#[test]
fn saved_choices_report_only_their_own_unreadable_history() {
    use worth_query_host::Media;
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
    let review = branches.preview_merge(frozen, None).unwrap();
    let mut choices = review.resolutions();
    assert_eq!(review.derived_conflicts().len(), 2);
    for dispute in review.derived_conflicts() {
        review
            .choose_derived(&mut choices, dispute, Side::Target)
            .unwrap();
    }
    drop(review);
    let visible = choose(
        &w.other.branches().preview_merge(frozen, None).unwrap(),
        Side::Target,
    );
    let home = reopen(w, &disk);
    let session = home.session(actor).unwrap();
    let restricted = home.session(other).unwrap();
    let segment = "blobs/segments/0000000000000001.seg";
    let bytes = disk.contents(segment).unwrap();
    let media = RamMedia::new(&disk);
    media.remove(segment).unwrap();
    let review = restricted
        .branches()
        .preview_merge(frozen, Some(&visible))
        .unwrap();
    assert!(review.derived_conflicts().is_empty());
    let result = restricted
        .branches()
        .merge_branch(frozen, Some(&visible), None, None);
    assert!(matches!(result, Err(Error::Authz(_))), "{result:?}");
    let branches = session.branches();
    let preview = branches.preview_merge(frozen, Some(&choices));
    let landing = branches.merge_branch(frozen, Some(&choices), None, None);
    assert!(
        matches!(preview, Err(Error::Store(_))) && matches!(landing, Err(Error::Store(_))),
        "{preview:?} {landing:?}"
    );
    media.append(segment, &bytes).unwrap();
    let digest = branches
        .preview_merge(frozen, Some(&choices))
        .unwrap()
        .digest();
    branches
        .merge_branch(frozen, Some(&choices), Some(digest), None)
        .unwrap();
}
