//! Only a clean structural plan can carry over from preview. Saves write
//! reviewer state, never a new authority or a new landing decision.
use super::super::fixture::Edit;
use super::{diverged, partial};
use worth_query_host::{
    Ability, BranchProtection, Grant, GrantTarget, RamDisk, RefusalKind, Rights, Run, Side, MAIN,
};

#[test]
fn both_heads_and_the_exact_choices_bind_the_reviewed_digest() {
    for move_source in [true, false] {
        let (_home, actor, source, bolt) = diverged(&RamDisk::new(), 42);
        let branches = actor.branches();
        let partial = partial(&actor, source, bolt, Side::Source);
        let review = branches.preview_merge(source, Some(&partial)).unwrap();
        let mut choices = review.resolutions();
        review
            .choose(&mut choices, &review.field_conflicts()[0], Side::Target)
            .unwrap();
        let mut other = choices.clone();
        review
            .choose(&mut other, &review.field_conflicts()[0], Side::Source)
            .unwrap();
        let wrong = branches
            .preview_merge(source, Some(&other))
            .unwrap()
            .digest();
        let preview = branches.preview_merge(source, Some(&choices)).unwrap();
        assert!(preview.conflicts().is_empty());
        let before = actor.pin().unwrap().commit();
        for (plan, digest) in [(&choices, wrong), (&other, preview.digest())] {
            let err = branches
                .merge_branch(source, Some(plan), Some(digest), None)
                .unwrap_err();
            assert_eq!(err.kind(), RefusalKind::Stale);
            assert_eq!(actor.pin().unwrap().commit(), before);
        }
        if move_source {
            branches.switch(source).unwrap();
        }
        actor
            .act::<Edit, _>(Run::Fresh, bolt.id(), None, |w| {
                w.set(bolt, super::Part::Y, 5)
            })
            .unwrap();
        branches.switch(MAIN).unwrap();
        let current = actor.pin().unwrap().commit();
        let err = branches
            .merge_branch(source, Some(&choices), Some(preview.digest()), None)
            .unwrap_err();
        assert_eq!(err.kind(), RefusalKind::Stale);
        assert_eq!(actor.pin().unwrap().commit(), current);
    }
}

#[test]
fn changed_protection_and_revoked_write_refuse_like_an_unreviewed_merge() {
    for protect in [true, false] {
        let (home, actor, source, bolt) = diverged(&RamDisk::new(), 42);
        let branches = actor.branches();
        let partial = partial(&actor, source, bolt, Side::Source);
        let review = branches.preview_merge(source, Some(&partial)).unwrap();
        let mut choices = review.resolutions();
        review
            .choose(&mut choices, &review.field_conflicts()[0], Side::Target)
            .unwrap();
        let preview = branches.preview_merge(source, Some(&choices)).unwrap();
        assert!(preview.conflicts().is_empty());
        let before = actor.pin().unwrap().commit();
        let gov = home.governance();
        if protect {
            gov.protect(MAIN, BranchProtection::open().forbid_merge_into())
                .unwrap();
        } else {
            gov.grant(&Grant::deny(
                gov.grant_id(b"block"),
                actor.principal(),
                Rights::of(&[Ability::Write]),
                GrantTarget::Entity(bolt.id()),
            ))
            .unwrap();
        }
        let refusal = |expected| {
            branches
                .merge_branch(source, Some(&choices), expected, None)
                .unwrap_err()
                .kind()
        };
        assert_eq!(refusal(Some(preview.digest())), refusal(None));
        assert_eq!(actor.pin().unwrap().commit(), before);
    }
}

#[test]
fn racing_a_save_never_substitutes_its_choices_or_resurrects_the_draft() {
    let (home, actor, source, bolt) = diverged(&RamDisk::new(), 42);
    let peer = home.session(actor.principal()).unwrap();
    let branches = actor.branches();
    let partial = partial(&actor, source, bolt, Side::Source);
    let review = branches.preview_merge(source, Some(&partial)).unwrap();
    let mut choices = review.resolutions();
    review
        .choose(&mut choices, &review.field_conflicts()[0], Side::Target)
        .unwrap();
    let mut other = choices.clone();
    review
        .choose(&mut other, &review.field_conflicts()[0], Side::Source)
        .unwrap();
    let saved = peer
        .branches()
        .preview_merge(source, Some(&other))
        .unwrap()
        .digest();
    let expected = branches
        .preview_merge(source, Some(&choices))
        .unwrap()
        .digest();
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|s| {
        let save = s.spawn(|| {
            barrier.wait();
            peer.branches()
                .save_merge_review_choices(source, &other, saved)
        });
        barrier.wait();
        branches
            .merge_branch(source, Some(&choices), Some(expected), None)
            .unwrap();
        if let Err(error) = save.join().unwrap() {
            assert_eq!(error.kind(), RefusalKind::Stale);
        }
    });
    let row = actor.pin().unwrap().view(bolt).unwrap();
    assert_eq!((row.x, row.cost.present()), (1, Some(42)));
    assert!(branches.resume_merge_review(source).unwrap().is_none());
}

#[test]
fn fast_forward_retires_a_dormant_draft_even_when_the_old_heads_return() {
    use super::{config, open_on, RamMedia};
    let disk = RamDisk::new();
    let (home, actor, source, bolt) = diverged(&disk, 42);
    let who = actor.principal();
    let branches = actor.branches();
    let original = branches.create("original").unwrap();
    let choices = partial(&actor, source, bolt, Side::Source);
    let digest = branches
        .preview_merge(source, Some(&choices))
        .unwrap()
        .digest();
    branches
        .save_merge_review_choices(source, &choices, digest)
        .unwrap();
    // Rewind to the fork point, land the source, then restore the exact
    // original target from its fork. Both landings are fast-forwards.
    for branch in [source, original] {
        actor
            .history()
            .undo(&actor.expected_head().unwrap())
            .unwrap();
        let preview = branches.preview_merge(branch, None).unwrap();
        assert!(preview.fast_forward());
        branches
            .merge_branch(branch, None, Some(preview.digest()), None)
            .unwrap();
    }
    assert_eq!(
        branches
            .preview_merge(source, Some(&choices))
            .unwrap()
            .digest(),
        digest
    );
    assert!(branches.resume_merge_review(source).unwrap().is_none());

    // Replay must retire the same source's draft, even with both heads restored.
    drop((actor, home));
    disk.crash();
    let home = open_on(RamMedia::new(&disk), config());
    let actor = home.session(who).unwrap();
    let branches = actor.branches();
    assert_eq!(
        branches
            .preview_merge(source, Some(&choices))
            .unwrap()
            .digest(),
        digest
    );
    assert!(branches.resume_merge_review(source).unwrap().is_none());
}
