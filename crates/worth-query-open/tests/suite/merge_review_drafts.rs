//! Review choices belong to a reader and two specific branch heads.
use worth_query_ops::OpsSessionBranchesExt;
mod decisions;
mod landing;
mod references;

use worth_query_decl::{Ability, EntityRef, Rights};
use worth_query_host::{BranchId, Grant, GrantTarget, Home, RefusalKind, Session, Side, MAIN};
use worth_query_open::{RamDisk, RamMedia};

use super::fixture::{config, grant, open_on, principal, Cad, Part, OWNER, SCOPE};

pub(super) fn diverged(
    disk: &RamDisk,
    cost: i64,
) -> (Home<Cad>, Session<Cad>, BranchId, EntityRef<Part>) {
    let home = open_on(RamMedia::new(disk), config());
    let actor = home.session(principal(&home, "reviewer", OWNER)).unwrap();
    let bolt = actor
        .act(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bolt"),
            x: 0,
            y: 0,
        })
        .unwrap();
    let source = actor.branches().create("feature").unwrap();
    for (branch, value) in [(source, cost), (MAIN, 1)] {
        actor.branches().switch(branch).unwrap();
        actor
            .act(crate::suite::fixture::EditCad {
                batch: crate::suite::fixture::CadOps {
                    ops: vec![
                        crate::suite::fixture::CadOp::SetPartCost {
                            part: bolt,
                            cost: value,
                        },
                        crate::suite::fixture::CadOp::SetPartX {
                            part: bolt,
                            x: if branch == MAIN { 1 } else { 2 },
                        },
                    ],
                },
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
) -> worth_query_host::ConflictReview<Cad> {
    let review = actor
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let mut choices = review.clone_merge().unwrap();
    let field = review
        .conflicts()
        .iter()
        .find(|c| c.matches_field(Part::COST) == Some(bolt))
        .unwrap();
    choices.resolve(field, side).unwrap();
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
    let preview = {
        let mut _r = choices.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    };
    assert_eq!(choices.digest().unwrap(), preview.digest().unwrap());
    assert_eq!(
        choices.proposal().unwrap().digest(),
        preview.digest().unwrap()
    );
    assert_eq!(preview.conflicts().len(), 1);
    let _ = branches.save_merge_review_choices(&choices).unwrap();
    assert_eq!(actor.pin().unwrap().commit(), before);
    assert_eq!(
        {
            let mut _r = choices.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        }
        .digest()
        .unwrap(),
        preview.digest().unwrap()
    );
    let expected = preview.digest().unwrap();
    drop(preview);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop((actor, home));
    let home = open_on(RamMedia::new(&disk), config());
    let actor = home.session(who).unwrap();
    let branches = actor.branches();
    let draft = branches.resume_merge_review(source).unwrap().unwrap();
    let (resumed, digest) = (draft.clone_merge().unwrap(), draft.digest().unwrap());
    assert_eq!(
        {
            let mut _r = resumed.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        }
        .digest()
        .unwrap(),
        digest
    );
    assert_eq!(digest, expected);
    assert!(branches
        .ref_transaction()
        .unwrap()
        .land(resumed.clone_merge().unwrap(), None)
        .is_err());
    assert_eq!(
        branches
            .resume_merge_review(source)
            .unwrap()
            .unwrap()
            .digest()
            .unwrap(),
        digest
    );
    let current = {
        let mut _r = resumed.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    };
    let mut resumed = current.clone_merge().unwrap();
    resumed
        .resolve(
            current
                .conflicts()
                .iter()
                .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                .unwrap(),
            Side::Target,
        )
        .unwrap();
    resumed.refresh().unwrap();
    branches
        .ref_transaction()
        .unwrap()
        .land(resumed, None)
        .unwrap();
    let row = actor.pin().unwrap().view(bolt).unwrap();
    assert_eq!((row.x, row.cost.present()), (1, Some(42)));
    actor.history().undo(&actor.branch_head().unwrap()).unwrap();
    assert_eq!(actor.pin().unwrap().commit(), before);
    assert!(branches.resume_merge_review(source).unwrap().is_none());
}

#[test]
fn either_head_moving_invalidates_the_draft() {
    for advance_source in [true, false] {
        let (_home, actor, source, bolt) = diverged(&RamDisk::new(), 42);
        let branches = actor.branches();
        let choices = partial(&actor, source, bolt, Side::Source);
        let _ = branches.save_merge_review_choices(&choices).unwrap();
        let old = {
            let mut _r = choices.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        };
        if advance_source {
            branches.switch(source).unwrap();
        }
        actor
            .act(crate::suite::fixture::SetPartY { part: bolt, y: 8 })
            .unwrap();
        branches.switch(MAIN).unwrap();
        let mut attempted = old.clone_merge().unwrap();
        assert_eq!(
            attempted
                .resolve(
                    old.conflicts()
                        .iter()
                        .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                        .unwrap(),
                    Side::Source
                )
                .unwrap_err()
                .kind(),
            RefusalKind::Stale
        );
        assert_eq!(
            branches.resume_merge_review(source).unwrap_err().kind(),
            RefusalKind::Stale
        );
        assert_eq!(
            choices.with_candidate(|_| Ok(())).unwrap_err().kind(),
            RefusalKind::Stale
        );
        assert_eq!(
            branches
                .ref_transaction()
                .unwrap()
                .land(choices.clone_merge().unwrap(), None)
                .unwrap_err()
                .kind(),
            RefusalKind::Stale
        );
        assert_eq!(
            branches
                .save_merge_review_choices(&choices)
                .unwrap_err()
                .kind(),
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
        let _ = actor
            .branches()
            .save_merge_review_choices(&choices)
            .unwrap();
        let old = actor
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap();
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
            .conflicts()
            .iter()
            .find(|c| c.matches_field(Part::COST) == Some(bolt))
            .unwrap();
        assert!(old
            .clone_merge()
            .unwrap()
            .resolve(field, Side::Source)
            .is_err());
        let mut redacted = choices.clone_merge().unwrap();
        let open = redacted.refresh().unwrap();
        let open_fields: Vec<_> = open
            .iter()
            .filter(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
            .collect();
        assert_eq!(open_fields.len(), 1);
        assert_eq!(open_fields[0].matches_field(Part::X), Some(bolt));
        assert_eq!(
            redacted.digest().unwrap(),
            actor
                .branches()
                .review(worth_query_host::ReviewTarget::Merge(source))
                .unwrap()
                .digest()
                .unwrap()
        );
        drop((actor, home));
        let home = open_on(RamMedia::new(&disk), config());
        let actor = home.session(who).unwrap();
        assert_eq!(
            actor.pin().unwrap().view(bolt).unwrap().cost,
            worth_query_decl::lowering::Disclosed::Withheld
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
    let _ = actor
        .branches()
        .save_merge_review_choices(&choices)
        .unwrap();
    assert!(peer
        .branches()
        .resume_merge_review(source)
        .unwrap()
        .is_none());
    let choices = partial(&peer, source, bolt, Side::Target);
    let second = {
        let mut _r = choices.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    };
    let _ = peer.branches().save_merge_review_choices(&choices).unwrap();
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
            .digest()
            .unwrap(),
        second.digest().unwrap()
    );
}

#[test]
fn a_draft_requires_row_read_and_branch_access_on_both_sides() {
    let (home, actor, source, bolt) = diverged(&RamDisk::new(), 9);
    let choices = partial(&actor, source, bolt, Side::Source);
    let branches = actor.branches();
    let digest = {
        let mut _r = choices.clone_merge().unwrap();
        _r.refresh().unwrap();
        _r
    }
    .digest()
    .unwrap();
    let _ = branches.save_merge_review_choices(&choices).unwrap();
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
            assert_eq!(result.unwrap_err().kind(), RefusalKind::Authz);
        } else {
            assert!(result.unwrap().is_none());
        }
        home.govern(|tx| tx.revoke(target, id)).unwrap();
        assert_eq!(
            branches
                .resume_merge_review(source)
                .unwrap()
                .unwrap()
                .digest()
                .unwrap(),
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
        let save = |reviewer: &Session<Cad>, choices: &worth_query_host::ConflictReview<Cad>| {
            let branches = reviewer.branches();
            let digest = {
                let mut _r = choices.clone_merge().unwrap();
                _r.refresh().unwrap();
                _r
            }
            .digest()
            .unwrap();
            let _ = branches.save_merge_review_choices(choices).unwrap();
            assert_eq!(
                branches
                    .resume_merge_review(source)
                    .unwrap()
                    .unwrap()
                    .digest()
                    .unwrap(),
                digest
            );
        };
        save(&actor, &choices);
        save(&actor, &partial(&actor, source, bolt, Side::Target));
        let reviewer = if two_reviewers { &peer } else { &actor };
        save(reviewer, &partial(reviewer, source, bolt, Side::Source));
        let current = {
            let mut _r = choices.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        };
        let mut choices = current.clone_merge().unwrap();
        choices
            .resolve(
                current
                    .conflicts()
                    .iter()
                    .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                    .unwrap(),
                Side::Target,
            )
            .unwrap();
        let branches = actor.branches();
        choices.refresh().unwrap();
        let digest = choices.digest().unwrap();
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        branches
            .ref_transaction()
            .unwrap()
            .land(choices.clone_merge().unwrap(), None)
            .unwrap();
        let landed = actor.pin().unwrap().commit();
        drop((actor, peer, home));
        let home = open_on(RamMedia::new(&disk), config());
        let actor = home.session(who).unwrap();
        assert_eq!(actor.pin().unwrap().commit(), landed);
        actor.history().undo(&actor.branch_head().unwrap()).unwrap();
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
