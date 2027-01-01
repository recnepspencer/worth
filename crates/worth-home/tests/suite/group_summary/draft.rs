//! Predicate admission independently of action retries and row write overlap.
use super::super::{
    effect_ledger::intent,
    fixture::lifecycle,
    gates::{spawn, Gate},
};
use super::{
    admit, insert, principal, schema, setup, total, Ability, Error, Home, HomeConfig, HomeId,
    RamDisk, RamMedia, Tx, Value, BUCKET, CELLS, HIDDEN, MAIN, MEMO, PRICE, SCOPE, SHEET, SUM,
};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_authz::{Grant, GrantTarget, Rights};
use worth_home::{CommitOutcome, ForkNote};
use worth_relational::{ConflictReason, DurabilityPolicy};
use worth_value::{Clock, MonotonicInstant, Timestamp};

fn read(home: &Home) -> Tx {
    home.begin(MAIN, Some(principal(1).into())).unwrap()
}

fn stale(outcome: CommitOutcome) {
    assert!(
        matches!(
            outcome,
            CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ReadSetChanged))
        ),
        "{outcome:?}"
    );
}

#[test]
fn disjoint_existing_holds_conflict_on_the_predicate_without_a_shared_write() {
    let (home, owner) = setup(&RamDisk::new());
    let who = principal(2);
    admit(&home, who, SCOPE, &[Ability::Read, Ability::Write]);
    let (left, right) = home
        .act(MAIN, |tx| {
            insert(tx, owner, 7, 100)?;
            Ok((insert(tx, owner, 7, 0)?, insert(tx, owner, 7, 0)?))
        })
        .unwrap()
        .0;
    let [first, second] = [left, right].map(|row| {
        let mut tx = home.begin(MAIN, Some(who.into())).unwrap();
        assert_eq!(tx.group_total(SUM, owner, &[Value::Int(7)]), Ok((3, 100)));
        tx.put(row, PRICE, vec![Value::Int(-60)]).unwrap();
        assert_eq!(tx.group_total(SUM, owner, &[Value::Int(7)]), Ok((3, 40)));
        tx
    });
    assert!(home.commit(first).is_committed());
    stale(home.commit(second));
    assert_eq!(total(&home, owner, 7), (3, 40));
}

#[test]
fn home_only_effect_rechecks_arrivals_departures_and_unchanged_groups() {
    for op in [
        "zero",
        "leave",
        "delete",
        "memo",
        "hidden",
        "otherBucket",
        "placement",
    ] {
        let (home, owner) = setup(&RamDisk::new());
        let row = home.act(MAIN, |tx| insert(tx, owner, 7, 100)).unwrap().0;
        let mut tx = read(&home);
        let bucket = if op == "zero" { 8 } else { 7 };
        assert_eq!(
            tx.group_total(SUM, owner, &[Value::Int(bucket)]).unwrap(),
            if bucket == 8 { (0, 0) } else { (1, 100) }
        );
        tx.enqueue_effect(intent(7));
        home.act(MAIN, |r| match op {
            "zero" | "otherBucket" => insert(r, owner, 8, 0).map(drop),
            "leave" => r.put(row, BUCKET, vec![Value::Int(8)]),
            "delete" => r.delete(row).map(drop),
            "memo" => r.put(row, MEMO, vec![Value::Int(9)]),
            "hidden" => {
                let hidden = r.create_owner(SHEET, HIDDEN)?;
                insert(r, hidden, 7, 100).map(drop)
            }
            "placement" => r.move_scope(owner, HIDDEN),
            _ => unreachable!(),
        })
        .unwrap();
        let outcome = home.commit(tx);
        let succeeds = matches!(op, "memo" | "hidden" | "otherBucket");
        if succeeds {
            assert!(outcome.is_committed(), "{op}: {outcome:?}");
        } else {
            stale(outcome);
        }
        assert_eq!(home.effects().unwrap().len(), usize::from(succeeds), "{op}");
    }
}

#[test]
fn an_erased_move_keeps_its_empty_base_and_member_reads() {
    for change in ["phantom", "compensate", "memo"] {
        let (home, owner) = setup(&RamDisk::new());
        let who = principal(2);
        admit(&home, who, SCOPE, &[Ability::Read, Ability::Write]);
        let (a, b) = home
            .act(MAIN, |tx| {
                Ok((insert(tx, owner, 7, 100)?, insert(tx, owner, 7, 0)?))
            })
            .unwrap()
            .0;
        let mut tx = home.begin(MAIN, Some(who.into())).unwrap();
        tx.put(a, BUCKET, vec![Value::Int(8)]).unwrap();
        assert_eq!(tx.group_total(SUM, owner, &[Value::Int(8)]), Ok((1, 100)));
        tx.put(a, BUCKET, vec![Value::Int(7)]).unwrap();
        tx.enqueue_effect(intent(8));
        home.act(MAIN, |r| match change {
            "phantom" => insert(r, owner, 8, 0).map(drop),
            "compensate" => {
                r.put(a, PRICE, vec![Value::Int(70)])?;
                r.put(b, PRICE, vec![Value::Int(30)])
            }
            _ => r.put(a, MEMO, vec![Value::Int(1)]),
        })
        .unwrap();
        let outcome = home.commit(tx);
        if change == "memo" {
            assert!(outcome.is_committed(), "{outcome:?}");
        } else {
            stale(outcome);
        }
        assert_eq!(home.effects().unwrap().len(), usize::from(change == "memo"));
    }
}

#[test]
fn class_and_destination_must_be_disclosed_by_committed_facts() {
    let (home, owner) = setup(&RamDisk::new());
    let row = home.act(MAIN, |tx| insert(tx, owner, 7, 100)).unwrap().0;
    assert!(home
        .begin(MAIN, None)
        .unwrap()
        .group_total(SUM, owner, &[Value::Int(7)])
        .is_err());
    let who = principal(2);
    admit(&home, who, SCOPE, &[Ability::Read, Ability::Write]);
    admit(&home, who, HIDDEN, &[Ability::Write]);
    let mut tx = home.begin(MAIN, Some(who.into())).unwrap();
    assert!(matches!(
        tx.group_total(PRICE, owner, &[Value::Int(7)]),
        Err(Error::Schema(_))
    ));
    assert!(matches!(
        tx.group_total(SUM, row, &[Value::Int(7)]),
        Err(Error::Schema(_))
    ));
    tx.move_scope(owner, HIDDEN).unwrap();
    assert_eq!(
        tx.group_total(SUM, owner, &[Value::Int(7)]),
        Err(Error::UnknownEntity(owner))
    );
    drop(tx);
    admit(&home, who, HIDDEN, &[Ability::Read, Ability::Write]);
    let mut tx = home.begin(MAIN, Some(who.into())).unwrap();
    tx.move_scope(owner, HIDDEN).unwrap();
    assert_eq!(tx.group_total(SUM, owner, &[Value::Int(7)]), Ok((1, 100)));
    tx.unrelate(CELLS.via, row, owner).unwrap();
    assert!(matches!(
        tx.group_total(SUM, owner, &[Value::Int(7)]),
        Err(Error::Law { .. })
    ));
    tx.relate(CELLS.via, row, owner).unwrap();
    tx.remove(row, PRICE).unwrap();
    assert!(matches!(
        tx.group_total(SUM, owner, &[Value::Int(7)]),
        Err(Error::Corrupt(_))
    ));
    tx.put(row, PRICE, vec![Value::Int(4)]).unwrap();
    assert_eq!(tx.group_total(SUM, owner, &[Value::Int(7)]), Ok((1, 4)));
    tx.delete(row).unwrap();
    assert_eq!(tx.group_total(SUM, owner, &[Value::Int(7)]), Ok((0, 0)));
}

#[test]
fn a_move_requires_access_to_the_leaf_at_both_placements() {
    let schema = super::priced(worth_authz::FieldPolicy::Sensitive)
        .reduction(super::measure("bank.cent"))
        .build()
        .unwrap();
    let home = super::open(&RamDisk::new(), schema, &super::clock());
    let owner = home
        .act(MAIN, |tx| {
            let owner = tx.create_owner(SHEET, SCOPE)?;
            insert(tx, owner, 7, -12)?;
            Ok(owner)
        })
        .unwrap()
        .0;
    let who = principal(2);
    let row: &[Ability] = &[Ability::Read, Ability::Write];
    let field: &[Ability] = &[Ability::Read, Ability::Write, Ability::ReadSensitive];
    for (before, after, expected) in [
        (row, field, Err(Error::ReductionWithheld)),
        (field, row, Err(Error::ReductionWithheld)),
        (field, field, Ok((1, -12))),
    ] {
        admit(&home, who, SCOPE, before);
        admit(&home, who, HIDDEN, after);
        let mut tx = home.begin(MAIN, Some(who.into())).unwrap();
        tx.move_scope(owner, HIDDEN).unwrap();
        assert_eq!(tx.group_total(SUM, owner, &[Value::Int(7)]), expected);
    }
}

#[test]
fn caught_denial_and_branch_discontinuity_still_fence_publication() {
    let (home, owner) = setup(&RamDisk::new());
    let hidden = home
        .act(MAIN, |tx| tx.create_owner(SHEET, HIDDEN))
        .unwrap()
        .0;
    let mut denied = read(&home);
    assert_eq!(
        denied.group_total(SUM, hidden, &[Value::Int(7)]),
        Err(Error::UnknownEntity(hidden))
    );
    denied.enqueue_effect(intent(1));
    admit(&home, principal(1), HIDDEN, &[Ability::Read]);
    stale(home.commit(denied));

    let mut rewind = read(&home);
    assert_eq!(rewind.group_total(SUM, owner, &[Value::Int(7)]), Ok((0, 0)));
    rewind.enqueue_effect(intent(2));
    home.undo(&home.branch_head(MAIN).unwrap(), None).unwrap();
    home.branch_head(MAIN)
        .and_then(|head| home.redo(&head, &head, None))
        .unwrap();
    assert!(matches!(
        home.commit(rewind),
        CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::Rewound))
    ));

    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(MAIN, |tx| lifecycle(tx, principal(1), fork))
        .unwrap();
    let mut lost = home.begin(fork, Some(principal(1).into())).unwrap();
    assert_eq!(lost.group_total(SUM, owner, &[Value::Int(7)]), Ok((0, 0)));
    lost.enqueue_effect(intent(3));
    home.delete_branch(fork, None, worth_home::DeleteNote::None)
        .unwrap();
    assert!(matches!(
        home.commit(lost),
        CommitOutcome::ProvenNoEffect(
            Error::Conflict(ConflictReason::BranchGone | ConflictReason::ReadSetChanged)
                | Error::UnknownBranch(_)
        )
    ));
    assert!(home.effects().unwrap().is_empty());
}

// The first sample refreshes seal authority. The second is the locked
// decision. Park at seal for concurrent writes, at decision for expiry.
#[derive(Default)]
struct Staged {
    samples: AtomicUsize,
    elapsed: AtomicUsize,
    gate: Gate,
}
impl Clock for Staged {
    fn monotonic(&self) -> MonotonicInstant {
        MonotonicInstant::from_nanos(0)
    }
    fn wall(&self) -> Result<Timestamp, worth_value::Error> {
        if self.samples.fetch_add(1, Ordering::SeqCst) == 1 {
            self.gate.pass();
        }
        Ok(Timestamp::from_unix_micros(
            1_000_000 + i64::try_from(self.elapsed.load(Ordering::SeqCst)).unwrap(),
        ))
    }
}

#[test]
fn home_recheck_rejects_authority_lost_after_the_attempt_reads() {
    let time = Arc::new(Staged::default());
    let cfg = HomeConfig::new(HomeId::from_bytes([9; 16]), time.clone());
    let home = Home::open(RamMedia::new(&RamDisk::new()), schema(), cfg)
        .unwrap()
        .0;
    let grant = admit(&home, principal(1), SCOPE, &[Ability::Read]);
    let owner = home
        .act(MAIN, |tx| tx.create_owner(SHEET, SCOPE))
        .unwrap()
        .0;
    // Park a direct, branch-local keyed receipt so MAIN can revoke the
    // grant through the durable queue. The receipt alone changes Home rows.
    let other = home
        .fork(MAIN, DurabilityPolicy::MemoryOnly, ForkNote::None)
        .unwrap();
    let head = home.branch_head(other).unwrap();
    let run = worth_home::KeyedRun::new(
        other,
        principal(1).into(),
        [1; 32],
        [2; 32],
        worth_home::KeyedRun::NEVER_RETIRED,
    );
    let writer = home.clone();
    let parked = time.clone();
    let attempt = run.clone();
    let pending = spawn(move || {
        writer.run_with_key(attempt, None, |tx, _| {
            tx.expect_head(&head)?;
            assert_eq!(tx.group_total(SUM, owner, &[Value::Int(7)]), Ok((0, 0)));
            parked.samples.store(1, Ordering::SeqCst);
            parked.gate.arm();
            Ok::<_, Error>(())
        })
    });
    time.gate.await_parked();
    let revoker = home.clone();
    let revoked = spawn(move || revoker.act(MAIN, |r| r.revoke(GrantTarget::Scope(SCOPE), grant)))
        .finish("revoke while the direct writer is parked");
    time.gate.release();
    revoked.unwrap();
    assert!(matches!(
        pending.finish("home-only receipt recheck"),
        Err(Error::Conflict(ConflictReason::ReadSetChanged))
    ));
    assert!(
        matches!(home.run_with_key(run, None, |tx, _| tx.group_total(SUM, owner, &[Value::Int(7)])),
        Err(Error::UnknownEntity(id)) if id == owner)
    );
}

#[test]
fn staged_grants_cannot_admit_and_expiry_after_seal_still_refuses() {
    let time = Arc::new(Staged::default());
    let cfg = HomeConfig::new(HomeId::from_bytes([9; 16]), time.clone());
    let home = Home::open(RamMedia::new(&RamDisk::new()), schema(), cfg)
        .unwrap()
        .0;
    let who = principal(1);
    let grant = admit(&home, who, SCOPE, &[]);
    let owner = home
        .act(MAIN, |tx| tx.create_owner(SHEET, SCOPE))
        .unwrap()
        .0;
    let allow = Grant::allow(
        grant,
        who,
        Rights::of(&[Ability::Read]),
        GrantTarget::Scope(SCOPE),
    )
    .expiring_at(Timestamp::from_unix_micros(1_000_001));
    let mut denied = read(&home);
    denied.grant(&allow).unwrap();
    assert_eq!(
        denied.group_total(SUM, owner, &[Value::Int(7)]),
        Err(Error::UnknownEntity(owner))
    );
    drop(denied);
    home.act(MAIN, |tx| tx.grant(&allow)).unwrap();
    let mut tx = read(&home);
    assert_eq!(tx.group_total(SUM, owner, &[Value::Int(7)]), Ok((0, 0)));
    tx.enqueue_effect(intent(10));
    time.samples.store(0, Ordering::SeqCst);
    time.gate.arm();
    let writer = home.clone();
    let pending = spawn(move || writer.commit(tx));
    time.gate.await_parked();
    time.elapsed.store(1, Ordering::SeqCst);
    time.gate.release();
    stale(pending.finish("expiry before publication"));
    assert!(home.effects().unwrap().is_empty());
}

#[test]
fn blind_floor_admission_expires_between_seal_and_publication() {
    let time = Arc::new(Staged::default());
    let cfg = HomeConfig::new(HomeId::from_bytes([9; 16]), time.clone());
    let home = Home::open(
        RamMedia::new(&RamDisk::new()),
        super::floor::protected(),
        cfg,
    )
    .unwrap()
    .0;
    let who = principal(1);
    let grant = admit(&home, who, SCOPE, &[Ability::Write]);
    let (owner, hold) = home
        .act(MAIN, |tx| {
            tx.grant(
                &Grant::allow(
                    grant,
                    who,
                    Rights::of(&[Ability::Read, Ability::Write]),
                    GrantTarget::Scope(SCOPE),
                )
                .expiring_at(Timestamp::from_unix_micros(1_000_001)),
            )?;
            let owner = tx.create_owner(SHEET, SCOPE)?;
            insert(tx, owner, 7, 100)?;
            Ok((owner, insert(tx, owner, 7, 0)?))
        })
        .unwrap()
        .0;
    let mut tx = read(&home);
    tx.put(hold, PRICE, vec![Value::Int(-60)]).unwrap();
    tx.enqueue_effect(intent(11));
    time.samples.store(0, Ordering::SeqCst);
    time.gate.arm();
    let writer = home.clone();
    let pending = spawn(move || writer.commit(tx));
    time.gate.await_parked();
    time.elapsed.store(1, Ordering::SeqCst);
    time.gate.release();
    stale(pending.finish("blind floor expiry"));
    assert!(home.effects().unwrap().is_empty());
    admit(&home, who, SCOPE, &[Ability::Read]);
    assert_eq!(total(&home, owner, 7), (2, 100));
}
