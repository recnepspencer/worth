//! Review choices belong to a reader and two specific branch heads.
mod decisions;
mod landing;
mod references;

use worth_query_decl::{Ability, EntityRef, Rights};
use worth_query_host::{
    Acted, BranchId, Grant, GrantTarget, Home, RefusalKind, Run, Session, Side, SnapshotRead, MAIN,
};
use worth_query_open::{RamDisk, RamMedia};

use super::fixture::{config, grant, open_on, part, principal, Cad, Edit, Part, OWNER, SCOPE};

pub(super) fn diverged(
    disk: &RamDisk,
    cost: i64,
) -> (Home<Cad>, Session<Cad>, BranchId, EntityRef<Part>) {
    let home = open_on(RamMedia::new(disk), config());
    let actor = home.session(principal(&home, "reviewer", OWNER)).unwrap();
    let (bolt, _) = actor
        .act(Run::fresh(actor.principal(), Edit {}), |w, _| {
            w.insert(part("bolt", 0, 0))
        })
        .and_then(Acted::executed)
        .unwrap();
    let source = actor.branches().create("feature").unwrap();
    for (branch, value) in [(source, cost), (MAIN, 1)] {
        actor.branches().switch(branch).unwrap();
        actor
            .act(Run::fresh(bolt, Edit {}), |w, _| {
                w.set(bolt, Part::COST, value)?;
                w.set(bolt, Part::X, if branch == MAIN { 1 } else { 2 })
            })
            .unwrap();
    }
    (home, actor, source, bolt)
}

fn partial(
    actor: &Session<Cad>,
    source: BranchId,
    bolt: EntityRef<Part>,
    side: Side,
) -> worth_query_host::MergeReview<Cad> {
    let review = actor.branches().review(source).unwrap();
    let mut choices = review.clone();
    let field = review
        .field_conflicts()
        .iter()
        .find(|c| c.is(Part::COST) == Some(bolt))
        .unwrap();
    choices.choose(field, side).unwrap();
    choices
}

#[test]
fn partial_choices_survive_reopen_without_moving_heads_and_land_once() {
    let disk = RamDisk::new();
    let (home, actor, source, bolt) = diverged(&disk, 42);
    let who = actor.principal();
    let choices = partial(&actor, source, bolt, Side::Source);
    let branches = actor.branches();
    let before = actor.pin().unwrap().commit();
    let preview = choices.clone().refresh().unwrap().0;
    assert_eq!(preview.conflicts().len(), 1);
    branches.save_merge_review_choices(&choices).unwrap();
    assert_eq!(actor.pin().unwrap().commit(), before);
    assert_eq!(
        choices.clone().refresh().unwrap().0.digest(),
        preview.digest()
    );
    let expected = preview.digest();
    drop(preview);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop((actor, home));
    let home = open_on(RamMedia::new(&disk), config());
    let actor = home.session(who).unwrap();
    let branches = actor.branches();
    let draft = branches.resume_merge_review(source).unwrap().unwrap();
    let (resumed, digest) = (draft.clone(), draft.digest());
    assert_eq!(resumed.clone().refresh().unwrap().0.digest(), digest);
    assert_eq!(digest, expected);
    assert!(branches
        .ref_transaction()
        .unwrap()
        .land(resumed.clone(), None)
        .is_err());
    assert_eq!(
        branches
            .resume_merge_review(source)
            .unwrap()
            .unwrap()
            .digest(),
        digest
    );
    let current = resumed.clone().refresh().unwrap().0;
    let mut resumed = current.clone();
    resumed
        .choose(&current.field_conflicts()[0], Side::Target)
        .unwrap();
    let complete = resumed.refresh().unwrap().0;
    branches
        .ref_transaction()
        .unwrap()
        .land(complete, None)
        .unwrap();
    let row = actor.pin().unwrap().view(bolt).unwrap();
    assert_eq!((row.x, row.cost.present()), (1, Some(42)));
    actor.undo(&actor.branch_head().unwrap()).unwrap();
    assert_eq!(actor.pin().unwrap().commit(), before);
    assert!(branches.resume_merge_review(source).unwrap().is_none());
}

#[test]
fn either_head_moving_invalidates_the_draft() {
    for advance_source in [true, false] {
        let (_home, actor, source, bolt) = diverged(&RamDisk::new(), 42);
        let branches = actor.branches();
        let choices = partial(&actor, source, bolt, Side::Source);
        branches.save_merge_review_choices(&choices).unwrap();
        let old = choices.clone().refresh().unwrap().0;
        if advance_source {
            branches.switch(source).unwrap();
        }
        actor
            .act(Run::fresh(bolt, Edit {}), |w, _| w.set(bolt, Part::Y, 8))
            .unwrap();
        branches.switch(MAIN).unwrap();
        let mut attempted = old.clone();
        assert_eq!(
            attempted
                .choose(&old.field_conflicts()[0], Side::Source)
                .unwrap_err()
                .refusal_kind(),
            RefusalKind::Stale
        );
        assert_eq!(
            branches
                .resume_merge_review(source)
                .unwrap_err()
                .refusal_kind(),
            RefusalKind::Stale
        );
        assert_eq!(
            choices
                .with_candidate(|_| Ok(()))
                .unwrap_err()
                .refusal_kind(),
            RefusalKind::Stale
        );
        assert_eq!(
            branches
                .ref_transaction()
                .unwrap()
                .land(choices.clone(), None)
                .unwrap_err()
                .refusal_kind(),
            RefusalKind::Stale
        );
        assert_eq!(
            branches
                .save_merge_review_choices(&choices)
                .unwrap_err()
                .refusal_kind(),
            RefusalKind::Stale
        );
    }
}

#[test]
fn a_newly_hidden_field_resumes_like_no_choice_in_either_world() {
    for cost in [42, 77] {
        let disk = RamDisk::new();
        let (home, actor, source, bolt) = diverged(&disk, cost);
        let who = actor.principal();
        let choices = partial(&actor, source, bolt, Side::Source);
        actor
            .branches()
            .save_merge_review_choices(&choices)
            .unwrap();
        let old = actor.branches().review(source).unwrap();
        home.govern(|tx| {
            tx.revoke(
                GrantTarget::Scope(SCOPE),
                worth_query_host::grant_named(b"reviewer"),
            )
        })
        .unwrap();
        grant(
            &home,
            ("row", who),
            &[Ability::Read],
            GrantTarget::Scope(SCOPE),
        );
        let field = old
            .field_conflicts()
            .iter()
            .find(|c| c.is(Part::COST) == Some(bolt))
            .unwrap();
        assert!(old.clone().choose(field, Side::Source).is_err());
        let (redacted, open) = choices.clone().refresh().unwrap();
        assert_eq!(open.fields.len(), 1);
        assert_eq!(open.fields[0].is(Part::X), Some(bolt));
        assert_eq!(
            redacted.digest(),
            actor.branches().review(source).unwrap().digest()
        );
        drop((actor, home));
        let home = open_on(RamMedia::new(&disk), config());
        let actor = home.session(who).unwrap();
        assert_eq!(
            actor.pin().unwrap().view(bolt).unwrap().cost,
            worth_query_decl::Disclosed::Withheld
        );
        assert!(actor
            .branches()
            .resume_merge_review(source)
            .unwrap()
            .is_none());
        assert!(actor
            .branches()
            .save_merge_review_choices(&choices)
            .is_err());
    }
}

#[test]
fn discarding_one_review_keeps_the_other_reviewers_choices_across_reopen() {
    let disk = RamDisk::new();
    let (home, actor, source, bolt) = diverged(&disk, 12);
    let who = actor.principal();
    let other = principal(&home, "other", OWNER);
    grant(
        &home,
        ("other@source", other),
        &[Ability::Read],
        GrantTarget::Branch(source),
    );
    let peer = home.session(other).unwrap();
    let choices = partial(&actor, source, bolt, Side::Source);
    actor
        .branches()
        .save_merge_review_choices(&choices)
        .unwrap();
    assert!(peer
        .branches()
        .resume_merge_review(source)
        .unwrap()
        .is_none());
    let choices = partial(&peer, source, bolt, Side::Target);
    let second = choices.clone().refresh().unwrap().0;
    peer.branches().save_merge_review_choices(&choices).unwrap();
    actor.branches().discard_merge_review(source).unwrap();
    drop((home, actor, peer));
    let home = open_on(RamMedia::new(&disk), config());
    assert!(home
        .session(who)
        .unwrap()
        .branches()
        .resume_merge_review(source)
        .unwrap()
        .is_none());
    assert_eq!(
        home.session(other)
            .unwrap()
            .branches()
            .resume_merge_review(source)
            .unwrap()
            .unwrap()
            .digest(),
        second.digest()
    );
}

#[test]
fn a_draft_requires_row_read_and_branch_access_on_both_sides() {
    let (home, actor, source, bolt) = diverged(&RamDisk::new(), 9);
    let choices = partial(&actor, source, bolt, Side::Source);
    let branches = actor.branches();
    let digest = choices.clone().refresh().unwrap().0.digest();
    branches.save_merge_review_choices(&choices).unwrap();
    for (target, ability) in [
        (GrantTarget::Entity(bolt.id()), Ability::Read),
        (GrantTarget::Branch(source), Ability::Read),
        (GrantTarget::Branch(MAIN), Ability::Read),
        (GrantTarget::Branch(source), Ability::Enter),
        (GrantTarget::Branch(MAIN), Ability::Enter),
    ] {
        let id = worth_query_host::grant_named(b"revoked");
        home.govern(|tx| {
            tx.grant(&Grant::deny(
                id,
                actor.principal(),
                Rights::of(&[ability]),
                target,
            ))
        })
        .unwrap();
        let result = branches.resume_merge_review(source);
        if ability == Ability::Enter {
            assert_eq!(result.unwrap_err().refusal_kind(), RefusalKind::Authz);
        } else {
            assert!(result.unwrap().is_none());
        }
        home.govern(|tx| tx.revoke(target, id)).unwrap();
        assert_eq!(
            branches
                .resume_merge_review(source)
                .unwrap()
                .unwrap()
                .digest(),
            digest
        );
    }
}

#[test]
fn private_reviewers_never_change_the_merge_id_and_landing_clears_both_drafts() {
    let land = |two_reviewers: bool| {
        let disk = RamDisk::new();
        let (home, actor, source, bolt) = diverged(&disk, 42);
        let who = actor.principal();
        let other = principal(&home, "other", OWNER);
        grant(
            &home,
            ("other@source", other),
            &[Ability::Read],
            GrantTarget::Branch(source),
        );
        let peer = home.session(other).unwrap();
        let before = actor.pin().unwrap().commit();
        let choices = partial(&actor, source, bolt, Side::Source);
        let save = |reviewer: &Session<Cad>, choices: &worth_query_host::MergeReview<Cad>| {
            let branches = reviewer.branches();
            let digest = choices.clone().refresh().unwrap().0.digest();
            branches.save_merge_review_choices(choices).unwrap();
            assert_eq!(
                branches
                    .resume_merge_review(source)
                    .unwrap()
                    .unwrap()
                    .digest(),
                digest
            );
        };
        save(&actor, &choices);
        save(&actor, &partial(&actor, source, bolt, Side::Target));
        let reviewer = if two_reviewers { &peer } else { &actor };
        save(reviewer, &partial(reviewer, source, bolt, Side::Source));
        let current = choices.clone().refresh().unwrap().0;
        let mut choices = current.clone();
        choices
            .choose(&current.field_conflicts()[0], Side::Target)
            .unwrap();
        let branches = actor.branches();
        let digest = choices.clone().refresh().unwrap().0.digest();
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        branches
            .ref_transaction()
            .unwrap()
            .land(choices.clone(), None)
            .unwrap();
        let landed = actor.pin().unwrap().commit();
        drop((actor, peer, home));
        let home = open_on(RamMedia::new(&disk), config());
        let actor = home.session(who).unwrap();
        assert_eq!(actor.pin().unwrap().commit(), landed);
        actor.undo(&actor.branch_head().unwrap()).unwrap();
        assert_eq!(actor.pin().unwrap().commit(), before);
        for id in [who, other] {
            assert!(home
                .session(id)
                .unwrap()
                .branches()
                .resume_merge_review(source)
                .unwrap()
                .is_none());
        }
        (before, digest, landed)
    };
    assert_eq!(land(false), land(true));
}

pub(super) fn carry_cases<const N: usize>(name: &str) -> Vec<[i64; N]> {
    let lean = include_str!("../../../../proofs/lean/merge_candidate/MergeCandidate.lean");
    let (_, cases) = lean.split_once(&format!("def {name} : List ")).unwrap();
    let (_, rows) = cases.split_once(":= [").unwrap();
    let (rows, _) = rows.split_once(']').unwrap();
    let cases: Vec<_> = rows
        .trim()
        .split("),")
        .map(|row| {
            row.trim()
                .strip_prefix('(')
                .unwrap()
                .trim_end_matches(')')
                .split(',')
                .map(|s| s.trim().parse().unwrap())
                .collect::<Vec<_>>()
                .try_into()
                .unwrap()
        })
        .collect();
    assert!(!cases.is_empty());
    cases
}
