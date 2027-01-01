use super::super::fixture::unbounded_work;
use super::*;
use std::time::Duration;
use worth_authz::{Grant, Rights};
use worth_store::{Error as StoreError, RamMedia};
use worth_value::Timestamp;

fn expire_voter(w: &World) {
    let rights = [
        Ability::Enter,
        Ability::Read,
        Ability::ReadSensitive,
        Ability::Approve,
    ];
    let target = GrantTarget::Branch(MAIN);
    let id = grant(&w.home, 85, &rights, target);
    let limited = Grant::allow(id, principal(85), Rights::of(&rights), target)
        .expiring_at(Timestamp::from_unix_micros(1_000_010));
    w.home.act(MAIN, |tx| tx.grant(&limited)).unwrap();
}

#[test]
fn voter_grant_expires_at_the_inclusive_publication_boundary() {
    let time = clock();
    let disk = RamDisk::new();
    let w = World::on(open(&disk, schema(), &time), disk);
    expire_voter(&w);
    let p = w.plan(1);
    w.vote(&p);
    let stage = w.stage(1, &p);
    let before = w.home.last_lsn();
    time.advance(Duration::from_micros(10)).unwrap();
    assert!(w.publish(stage).is_err());
    assert_eq!(w.home.last_lsn(), before);
    assert!(matches!(w.claim(1, &p), SignedLookup::Available(_)));
}

fn wide(limit: u64) -> Result<(), Error> {
    let disk = RamDisk::new();
    let options = config(&clock()).with_max_commit_bytes(limit);
    let home = Home::open(RamMedia::new(&disk), schema(), options)?.0;
    let w = World::on(home, disk);
    let p = w.plan_with(1, |tx| {
        let value = Value::text("x".repeat(worth_relational::SPILL_THRESHOLD_BYTES - 1));
        for _ in 0..1030 {
            let row = tx.create(super::super::fixture::NODE, 0, worth_id::ScopeKey::DEFAULT)?;
            tx.put(row, LABEL, vec![value.clone()])?;
        }
        Ok(())
    });
    w.vote(&p);
    let before = w.home.last_lsn();
    let SignedLookup::Available(claim) = w.claim(1, &p) else {
        panic!("claim")
    };
    let result = p
        .prepare(&w.home, claim, None, |_| Ok::<_, Error>(None))
        .and_then(|stage| w.publish(stage));
    assert_eq!(
        w.home.last_lsn().get(),
        before.get() + u64::from(result.is_ok())
    );
    assert_eq!(
        matches!(w.claim(1, &p), SignedLookup::Published(..)),
        result.is_ok()
    );
    result.map(drop)
}

#[test]
fn whole_record_fits_exactly_or_refuses_one_byte_over() {
    // Measure both the sealed candidate and the final record with its edits.
    let mut limit = 16 << 20;
    for _ in 0..2 {
        match wide(limit) {
            Err(Error::Store(StoreError::TooLarge { bytes, limit: cap })) if cap == limit => {
                limit = bytes
            }
            Ok(()) => break,
            other => panic!("unexpected admission {other:?}"),
        }
    }
    assert!(limit > 16 << 20);
    assert!(
        matches!(wide(limit - 1), Err(Error::Store(StoreError::TooLarge { bytes, .. })) if bytes == limit)
    );
    wide(limit).unwrap();
}

#[test]
fn returning_to_the_same_source_commit_does_not_restore_its_generation() {
    let w = World::new();
    let p = w.plan(1);
    w.vote(&p);
    let staged = w.stage(1, &p);
    let reviewed = w.home.branch(w.source).unwrap();
    w.home
        .undo(&w.home.branch_head(w.source).unwrap(), None)
        .unwrap();
    w.home
        .branch_head(w.source)
        .and_then(|head| w.home.redo(&head, &head, None))
        .unwrap();
    let actual = w.home.branch(w.source).unwrap();
    assert_eq!(reviewed.head, actual.head);
    assert_ne!(reviewed.movement_generation, actual.movement_generation);
    let before = w.home.last_lsn();
    assert!(w.publish(staged).is_err());
    assert_eq!(w.home.last_lsn(), before);
    assert!(matches!(w.claim(1, &p), SignedLookup::Available(_)));
    assert_ne!(w.plan(1).proposal().digest(), p.proposal().digest());
}

#[test]
fn ordinary_and_signed_requests_share_the_claim_and_never_replay_each_other() {
    use worth_home::{KeyedOutcome, KeyedRun};
    let w = World::new();
    let p = w.plan(1);
    w.vote(&p);
    let ordinary = |k, issued| {
        let request = KeyedRun::new(
            MAIN,
            WHO.into(),
            [k; 32],
            p.proposal().digest().to_bytes(),
            issued,
        );
        w.home
            .run_with_key(request, None, |_, _| Ok::<_, Error>(()))
            .unwrap()
    };
    let never = worth_relational::NEVER_RETIRED;
    let staged = w.stage(1, &p);
    assert!(matches!(ordinary(1, never), KeyedOutcome::InFlight));
    let commit = w.publish(staged).unwrap().commit().unwrap();
    assert!(matches!(ordinary(1, never), KeyedOutcome::Conflict));
    assert!(matches!(
        ordinary(2, Timestamp::from_unix_micros(1)),
        KeyedOutcome::Executed(..)
    ));
    assert!(matches!(w.claim(2, &p), SignedLookup::Conflict));
    assert_eq!(
        w.home
            .retire_keyed_runs(Timestamp::from_unix_micros(2))
            .unwrap(),
        1
    );
    assert!(matches!(w.claim(1, &p), SignedLookup::Published(_, id, _) if id == commit));
}

#[test]
fn losing_a_tag_compare_or_source_protection_publishes_no_other_edits() {
    for tag in [true, false] {
        let w = World::new();
        let p = w.plan(1);
        w.vote(&p);
        let stage = w.stage(1, &p);
        let head = w.home.branch(MAIN).unwrap().head;
        if tag {
            w.home
                .change_branch_tag(MAIN, Reader::new(WHO), 7, None, Some(head))
                .unwrap();
        } else {
            w.home
                .set_sharing(
                    w.source,
                    Sharing::Shared(BranchProtection::open().forbid_merge_as_source()),
                    None,
                )
                .unwrap();
        }
        let before = w.home.last_lsn();
        let result = w.publish(stage);
        if tag {
            assert!(matches!(result, Err(Error::TagMoved)), "{result:?}");
        } else {
            assert!(matches!(result, Err(Error::MergePlanChanged)), "{result:?}");
        }
        assert_eq!(w.home.last_lsn(), before);
        assert_eq!(w.home.branch(MAIN).unwrap().head, head);
        assert!(w
            .home
            .home_records()
            .unwrap()
            .named_branch("verified")
            .unwrap()
            .is_none());
        assert!(matches!(w.claim(1, &p), SignedLookup::Available(_)));
    }
}

#[test]
fn expiry_during_spill_flush_rechecks_the_voter_before_submission() {
    for micros in [9, 10] {
        let disk = RamDisk::new();
        let time = clock();
        let barrier = Arc::new(Gate::default());
        let media = GatedMedia::new(&disk, Gated::BlobSync, &barrier);
        let home = Home::open_shared(media, schema(), config(&time)).unwrap().0;
        let w = World::on(home, disk);
        expire_voter(&w);
        let p = w.plan_with(1, |tx| {
            tx.put(w.row, NOTE, vec![Value::text("a".repeat(70000))])
        });
        w.vote(&p);
        let stage = w.stage(1, &p);
        let before = w.home.last_lsn();
        barrier.arm();
        std::thread::scope(|s| {
            let job = s.spawn(|| w.publish(stage));
            barrier.await_parked();
            time.advance(Duration::from_micros(micros)).unwrap();
            barrier.release();
            assert_eq!(job.join().unwrap().is_ok(), micros < 10);
        });
        assert_eq!(
            w.home.last_lsn().get(),
            before.get() + u64::from(micros < 10)
        );
        assert_eq!(
            matches!(w.claim(1, &p), SignedLookup::Published(..)),
            micros < 10
        );
    }
}

#[test]
fn criss_cross_resolution_and_action_survive_the_same_reopen() {
    use worth_relational::{ConflictKind, Resolutions, Side};
    let w = World::new();
    let home = &w.home;
    let merge = super::super::governed::as_principal(84);
    act_as(home, (MAIN, 84), |tx| {
        tx.put(w.row, NOTE, vec![Value::Int(5)])
    })
    .unwrap();
    let left = fork(home);
    home.merge_branch(MAIN, w.source, &merge, None).unwrap();
    home.merge_branch(w.source, left, &merge, None).unwrap();
    act_as(home, (w.source, 84), |tx| {
        tx.put(w.row, LABEL, vec![Value::Int(6)])
    })
    .unwrap();
    let terms = BranchIntent::default();
    let refs = home
        .ref_transaction(MAIN, Reader::new(WHO))
        .tag(7, None, LandedCommit);
    let mut decisions = Resolutions::new();
    let (reviewed, _) = refs
        .review_merge(w.source, &decisions, WHO, &terms, &unbounded_work())
        .unwrap();
    let conflicts = &reviewed.preview.conflicts;
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].kind(), ConflictKind::BasesDisagree);
    decisions.choose(&conflicts[0], Side::Source);
    let (resolved, _) = refs
        .review_merge(w.source, &decisions, WHO, &terms, &unbounded_work())
        .unwrap();
    let action = ActionPlan::new("register", 1, w.row, [7; 32], review(distinct(2)));
    let p = refs
        .plan_signed(
            (&resolved.preview.proposal, &decisions),
            &terms,
            action,
            [1; 32],
            &unbounded_work(),
            |tx, view| {
                assert_eq!(
                    view.get(w.row, LABEL)?.unwrap().fields()[0].value(),
                    Some(&Value::Int(6))
                );
                tx.put(w.row, NOTE, vec![Value::Int(7)])
            },
        )
        .unwrap();
    w.vote(&p);
    let id = w.publish(w.stage(1, &p)).unwrap().commit().unwrap();
    drop((p, w.home));
    w.disk.crash();
    let reopened = open(&w.disk, schema(), &clock());
    assert_eq!(reopened.branch(MAIN).unwrap().head, id);
    for (column, value) in [(LABEL, 6), (NOTE, 7)] {
        assert_eq!(
            reopened
                .begin(MAIN, None)
                .unwrap()
                .get(w.row, column)
                .unwrap(),
            Some(vec![Value::Int(value)])
        );
    }
}
