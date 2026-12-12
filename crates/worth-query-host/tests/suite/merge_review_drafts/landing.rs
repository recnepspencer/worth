//! Only a clean structural plan can carry over from preview. Saves write
//! reviewer state, never a new authority or a new landing decision.
use super::super::fixture::{Edit, Part};
use super::{diverged, partial};
use worth_query_host::{
    Ability, BranchProtection, ChooseField, Grant, GrantTarget, RamDisk, RefusalKind, Rights, Run,
    Side, MAIN,
};

#[test]
fn both_heads_and_the_exact_choices_bind_the_reviewed_digest() {
    for move_source in [true, false] {
        let (_home, actor, source, bolt) = diverged(&RamDisk::new(), 42);
        let branches = actor.branches();
        let mut choices = partial(bolt);
        choices.choose_field(bolt, Part::X, Side::Target);
        let mut other = choices.clone();
        other.choose_field(bolt, Part::X, Side::Source);
        let wrong = branches.preview_merge(source, &other).unwrap().digest();
        let preview = branches.preview_merge(source, &choices).unwrap();
        assert!(preview.conflicts().is_empty());
        let before = actor.pin().unwrap().commit();
        for (plan, digest) in [(&choices, wrong), (&other, preview.digest())] {
            let err = branches
                .merge_branch(source, plan, Some(digest), None)
                .unwrap_err();
            assert_eq!(err.kind(), RefusalKind::Stale);
            assert_eq!(actor.pin().unwrap().commit(), before);
        }
        if move_source {
            branches.switch(source).unwrap();
        }
        actor
            .act::<Edit, _>(Run::Fresh, bolt.id(), None, |w| w.set(bolt, Part::Y, 5))
            .unwrap();
        branches.switch(MAIN).unwrap();
        let current = actor.pin().unwrap().commit();
        let err = branches
            .merge_branch(source, &choices, Some(preview.digest()), None)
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
        let mut choices = partial(bolt);
        choices.choose_field(bolt, Part::X, Side::Target);
        let preview = branches.preview_merge(source, &choices).unwrap();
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
                .merge_branch(source, &choices, expected, None)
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
    let mut choices = partial(bolt);
    choices.choose_field(bolt, Part::X, Side::Target);
    let mut other = choices.clone();
    other.choose_field(bolt, Part::X, Side::Source);
    let saved = peer
        .branches()
        .preview_merge(source, &other)
        .unwrap()
        .digest();
    let expected = branches.preview_merge(source, &choices).unwrap().digest();
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|s| {
        let save = s.spawn(|| {
            barrier.wait();
            peer.branches()
                .save_merge_review_choices(source, &other, saved)
        });
        barrier.wait();
        branches
            .merge_branch(source, &choices, Some(expected), None)
            .unwrap();
        if let Err(error) = save.join().unwrap() {
            assert_eq!(error.kind(), RefusalKind::Stale);
        }
    });
    let row = actor.pin().unwrap().view(bolt).unwrap();
    assert_eq!((row.x, row.cost.present()), (1, Some(42)));
    assert!(branches.resume_merge_review(source).unwrap().is_none());
}
