//! Only a clean structural plan can carry over from preview. Saves write
//! reviewer state, never a new authority or a new landing decision.
use super::super::fixture::Edit;
use super::{diverged, partial};
use worth_query_decl::{Ability, BranchProtection, Rights};
use worth_query_host::{Grant, GrantTarget, RefusalKind, Run, Side, SnapshotRead, MAIN};
use worth_query_open::RamDisk;
use worth_query_ops::OpsConflictReviewExt;

#[test]
fn both_heads_and_the_exact_choices_bind_the_reviewed_digest() {
    for move_source in [true, false] {
        let (_home, actor, source, bolt) = diverged(&RamDisk::new(), 42);
        let branches = actor.branches();
        let partial = partial(&actor, source, bolt, Side::Source);
        let review = {
            let mut _r = partial.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        };
        let mut choices = review.clone_merge().unwrap();
        choices
            .resolve(
                review
                    .conflicts()
                    .iter()
                    .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                    .unwrap(),
                Side::Target,
            )
            .unwrap();
        let mut other = choices.clone_merge().unwrap();
        other
            .resolve(
                review
                    .conflicts()
                    .iter()
                    .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                    .unwrap(),
                Side::Source,
            )
            .unwrap();
        let mut other_refreshed = other.clone_merge().unwrap();
        other_refreshed.refresh().unwrap();
        let wrong = other_refreshed.digest().unwrap();
        let mut preview = choices.clone_merge().unwrap();
        preview.refresh().unwrap();
        assert!(preview.conflicts().is_empty());
        assert_ne!(preview.digest().unwrap(), wrong);
        if move_source {
            branches.switch(source).unwrap();
        }
        actor
            .act(Run::fresh(bolt, Edit {}), |w, _| {
                w.set(bolt, super::Part::Y, 5)
            })
            .unwrap();
        branches.switch(MAIN).unwrap();
        let current = actor.pin().unwrap().commit();
        let err = branches
            .ref_transaction()
            .unwrap()
            .land(choices.clone_merge().unwrap(), None)
            .unwrap_err();
        assert_eq!(err.kind(), RefusalKind::Stale);
        let worth_query_host::LandingOutcome::NotReady { review, reopened } =
            choices.commit(None, None).unwrap()
        else {
            panic!("moving either head must require another submission");
        };
        assert!(reopened.is_empty());
        assert!(review.conflicts().is_empty());
        assert_ne!(preview.digest().unwrap(), review.digest().unwrap());
        assert_eq!(actor.pin().unwrap().commit(), current);
    }
}

#[test]
fn changed_protection_and_revoked_write_refuse_like_an_unreviewed_merge() {
    for protect in [true, false] {
        let (home, actor, source, bolt) = diverged(&RamDisk::new(), 42);
        let branches = actor.branches();
        let partial = partial(&actor, source, bolt, Side::Source);
        let review = {
            let mut _r = partial.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        };
        let mut choices = review.clone_merge().unwrap();
        choices
            .resolve(
                review
                    .conflicts()
                    .iter()
                    .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                    .unwrap(),
                Side::Target,
            )
            .unwrap();
        let mut preview = choices.clone_merge().unwrap();
        preview.refresh().unwrap();
        assert!(preview.conflicts().is_empty());
        let before = actor.pin().unwrap().commit();
        let gov = worth_query_ops::OpsHome::new(&home).governance();
        if protect {
            gov.protect(MAIN, BranchProtection::open().forbid_merge_into())
                .unwrap();
        } else {
            home.govern(|tx| {
                tx.grant(&Grant::deny(
                    worth_query_host::grant_named(b"block"),
                    actor.principal(),
                    Rights::of(&[Ability::Write]),
                    GrantTarget::Entity(bolt.id()),
                ))
            })
            .unwrap();
        }
        let exact = branches
            .ref_transaction()
            .unwrap()
            .land(choices.clone_merge().unwrap(), None)
            .unwrap_err();
        assert_eq!(choices.commit(None, None).unwrap_err().kind(), exact.kind());
        assert_eq!(actor.pin().unwrap().commit(), before);
    }
}

#[test]
fn racing_a_save_never_substitutes_its_choices_or_resurrects_the_draft() {
    let (home, actor, source, bolt) = diverged(&RamDisk::new(), 42);
    let peer = home.session(actor.principal()).unwrap();
    let branches = actor.branches();
    let partial = partial(&actor, source, bolt, Side::Source);
    let review = {
        let mut _r = partial.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    };
    let mut choices = review.clone_merge().unwrap();
    choices
        .resolve(
            review
                .conflicts()
                .iter()
                .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                .unwrap(),
            Side::Target,
        )
        .unwrap();
    let mut other = choices.clone_merge().unwrap();
    other
        .resolve(
            review
                .conflicts()
                .iter()
                .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                .unwrap(),
            Side::Source,
        )
        .unwrap();
    let saved = {
        let mut _r = other.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    }
    .digest()
    .unwrap();
    let expected = {
        let mut _r = choices.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    }
    .digest()
    .unwrap();
    assert_ne!(saved, expected);
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|s| {
        let save = s.spawn(|| {
            barrier.wait();
            peer.branches().save_merge_review_choices(&other)
        });
        barrier.wait();
        branches
            .ref_transaction()
            .unwrap()
            .land(choices.clone_merge().unwrap(), None)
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
    let digest = {
        let mut _r = choices.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    }
    .digest()
    .unwrap();
    let _ = branches.save_merge_review_choices(&choices).unwrap();
    // Rewind to the fork point, land the source, then restore the exact
    // original target from its fork. Both landings are fast-forwards.
    for branch in [source, original] {
        actor.history().undo(&actor.branch_head().unwrap()).unwrap();
        let preview = branches
            .review(worth_query_host::ReviewTarget::Merge(branch))
            .unwrap();
        assert!(preview.fast_forward());
        branches
            .merge_branch(branch, Some(preview.digest().unwrap()), None)
            .unwrap();
    }
    assert_eq!(
        {
            let mut _r = choices.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        }
        .digest()
        .unwrap(),
        digest
    );
    assert!(branches.resume_merge_review(source).unwrap().is_none());

    // Replay must retire the same source's draft, even with both heads restored.
    drop((actor, home));
    disk.crash();
    let home = open_on(RamMedia::new(&disk), config());
    let actor = home.session(who).unwrap();
    let branches = actor.branches();
    let mut re = partial(&actor, source, bolt, Side::Source);
    re.refresh().unwrap();
    assert_eq!(re.digest().unwrap(), digest);
    assert!(branches.resume_merge_review(source).unwrap().is_none());
}
