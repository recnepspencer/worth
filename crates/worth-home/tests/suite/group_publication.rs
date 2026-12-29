//! Park an unrelated durable action at manifest replacement. Queue exact
//! actions behind it in a known order, then let the next leader proceed.
mod archive;
mod deferred_incarnation;
mod direct;
mod limits;
mod support;
mod time;
mod unwind;
mod visibility;
mod wakeups;

use std::sync::Arc;
use std::time::Duration;

use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_home::{CommitOutcome, Home};
use worth_id::EntityId;
use worth_relational::{ConflictReason, Error, ObservationRevision, Tx, MAIN};
use worth_store::{Error as Storage, MediaOp, RamDisk, RamMedia};
use worth_value::{Clock, SystemClock, Timestamp, Value};

use super::fixture::{
    admit, clock, config, label, principal, schema, text, told, LABEL, LENGTH, SCOPE,
};
use super::gates::{spawn, Gate, Gated, GatedMedia, Running, DEADLOCK};

fn enqueue(home: &Home, tx: Tx) -> Running<CommitOutcome> {
    let count = home.queued_commits();
    let owner = home.clone();
    let mut worker = spawn(move || owner.commit(tx));
    await_admission(home, count, &mut worker);
    worker
}

fn await_admission<T>(home: &Home, count: usize, worker: &mut Running<T>) {
    let timer = SystemClock::default();
    let at = timer.monotonic();
    while home.queued_commits() == count {
        assert!(
            !worker.finished(),
            "submission refused before queue admission"
        );
        assert!(timer.monotonic().saturating_duration_since(at) < DEADLOCK);
        std::thread::yield_now();
    }
}

fn pause(home: &Home, gate: &Gate) -> Running<CommitOutcome> {
    let mut tx = home.begin(MAIN, None).unwrap();
    tx.set_principal(principal(88), true).unwrap();
    gate.arm();
    let home = home.clone();
    let worker = spawn(move || home.commit(tx));
    gate.await_parked();
    worker
}

fn fixture(home: &Home) -> Vec<EntityId> {
    leased_subjects(home, 8)
}

fn leased_subjects(home: &Home, count: i64) -> Vec<EntityId> {
    let actor = principal(1);
    admit(home, actor, SCOPE, &[Ability::Read, Ability::Write]);
    let mut tx = home.begin(MAIN, None).unwrap();
    let mut subjects = Vec::new();
    for n in 0..count {
        let id = label(&mut tx, &format!("subject-{n}"), n);
        tx.set_principal(id, true).unwrap();
        subjects.push(id);
    }
    home.commit(tx).into_result().unwrap();
    subjects.sort();
    let mut tx = home.begin(MAIN, Some(actor.into())).unwrap();
    for &id in &subjects {
        home.acquire_lease(&mut tx, id, actor, None, Duration::from_secs(5))
            .unwrap();
    }
    home.commit(tx).into_result().unwrap();
    subjects
}

fn renewal(home: &Home, subject: EntityId) -> Tx {
    let mut tx = home.begin(MAIN, Some(principal(1).into())).unwrap();
    home.renew_lease(&mut tx, subject, 1, Duration::from_secs(10))
        .unwrap();
    tx
}

#[test]
fn one_flush_preserves_ordered_live_changes_historical_heads_and_replayed_renewals() {
    for checkpoint in [false, true] {
        let disk = RamDisk::new();
        let gate = Arc::new(Gate::default());
        let media = GatedMedia::new(&disk, Gated::Manifest, &gate);
        let home = Home::open_shared(media, schema(), config(&clock()))
            .unwrap()
            .0;
        let subjects = fixture(&home);
        let actor = principal(1);
        if checkpoint {
            home.checkpoint().unwrap();
        }
        let generation = home.expected_head(MAIN).unwrap().movement_generation();
        let watch = home.subscribe(MAIN, actor).unwrap();
        let lead = pause(&home, &gate);
        let before = home.media_counters();
        let start = home.last_lsn().get();
        let renewals: Vec<_> = subjects
            .iter()
            .rev()
            .map(|&id| enqueue(&home, renewal(&home, id)))
            .collect();
        let mut edits = Vec::new();
        for (name, rank) in [("one", 11), ("two", 12)] {
            let mut tx = home.begin(MAIN, None).unwrap();
            let id = label(&mut tx, name, rank);
            edits.push((id, enqueue(&home, tx)));
        }
        assert!(told(&watch).0.is_empty());
        gate.release();
        assert!(lead.finish("leader").is_committed());
        for (i, worker) in renewals.into_iter().rev().enumerate() {
            let receipt = worker.finish("renewal").into_result().unwrap();
            assert_eq!(receipt.lsn(), start + 1 + i as u64);
            assert_eq!(receipt.head(), None);
        }
        let mut history = Vec::new();
        for (id, worker) in edits {
            let receipt = worker.finish("edit").into_result().unwrap();
            assert_eq!(receipt.lsn(), start + 9 + history.len() as u64);
            let cut = receipt.head().unwrap();
            assert_eq!(
                cut.movement_generation(),
                generation + 1 + history.len() as u64
            );
            history.push((id, cut.head()));
        }
        let spent = home.media_counters().since(&before);
        // One WAL append+sync for the group, plus two durable_tail writes+syncs
        // (parked leader + grouped batch), and zero manifest atomic replaces.
        assert_eq!(
            (spent.writes, spent.full_syncs, spent.atomic_replaces),
            (3, 3, 0)
        );
        let (changes, missed) = told(&watch);
        assert_eq!(missed, 0);
        assert_eq!(
            changes
                .iter()
                .map(|c| (c.branch, c.head))
                .collect::<Vec<_>>(),
            history
                .iter()
                .map(|(_, id)| (MAIN, *id))
                .collect::<Vec<_>>()
        );
        drop(watch);
        let verify = |home: &Home| {
            for (i, &(_, commit)) in history.iter().enumerate() {
                let view = home.view(MAIN, actor, Some(commit)).unwrap();
                for (j, &(node, _)) in history.iter().enumerate() {
                    assert_eq!(view.get(node, LENGTH).unwrap().is_some(), j <= i);
                }
            }
            let view = home.view(MAIN, actor, None).unwrap();
            for &id in &subjects {
                let row = view.lease(id).unwrap().unwrap();
                assert_eq!((row.generation, row.revision, row.holder), (1, 2, actor));
                assert_eq!(row.expires_at, Timestamp::from_unix_micros(11_000_000));
            }
        };
        verify(&home);
        disk.crash();
        drop(home);
        let (again, report) = Home::open(RamMedia::new(&disk), schema(), config(&clock())).unwrap();
        assert_eq!(report.from_checkpoint, checkpoint);
        assert!(report.replayed >= 11);
        verify(&again);
    }
}

#[test]
fn byte_limit_keeps_actions_intact_and_hidden_siblings_out_of_live_delivery() {
    use super::fixture::NODE;
    use worth_authz::FieldPolicy;
    use worth_id::ScopeKey;
    use worth_relational::{AspectDecl, Schema};

    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&RamDisk::new(), Gated::Manifest, &gate);
    let table = Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(LABEL, NODE, &[FieldPolicy::Open; 9]))
        .build()
        .unwrap();
    let home = Home::open_shared(media, table, config(&clock())).unwrap().0;
    let actor = principal(2);
    admit(&home, actor, SCOPE, &[Ability::Read]);
    let watch = home.subscribe(MAIN, actor).unwrap();
    let lead = pause(&home, &gate);
    let start = home.last_lsn().get();
    let before = home.media_counters();
    let mut workers = Vec::new();
    for (scope, size) in [
        (SCOPE, 140),
        (ScopeKey::__from_raw_storage(7), 1),
        (SCOPE, 140),
    ] {
        let mut tx = home.begin(MAIN, None).unwrap();
        let id = tx.create(NODE, 0, scope).unwrap();
        // Nine fields, each short enough to stay in the record.
        let field = Value::text("a".repeat((size << 10) / 9));
        tx.put(id, LABEL, vec![field; 9]).unwrap();
        workers.push(enqueue(&home, tx));
    }
    gate.release();
    assert!(lead.finish("leader").is_committed());
    let mut commits = Vec::new();
    for (i, worker) in workers.into_iter().enumerate() {
        let receipt = worker.finish("edit").into_result().unwrap();
        assert_eq!(receipt.lsn(), start + 1 + i as u64);
        commits.push(receipt.commit());
    }
    let spent = home.media_counters().since(&before);
    // Two WAL appends+syncs plus three durable_tail writes+syncs, zero replaces.
    assert_eq!(
        (spent.writes, spent.full_syncs, spent.atomic_replaces),
        (5, 5, 0)
    );
    let (changes, missed) = told(&watch);
    assert_eq!(missed, 0);
    assert_eq!(
        changes.iter().map(|c| Some(c.head)).collect::<Vec<_>>(),
        [commits[0], commits[2]]
    );
}

#[test]
fn rejected_siblings_neither_consume_positions_nor_leak_writes() {
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&RamDisk::new(), Gated::Manifest, &gate);
    let home = Home::open_shared(media, schema(), config(&clock()))
        .unwrap()
        .0;
    let subject = fixture(&home)[0];
    let reader = principal(2);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let lead = pause(&home, &gate);
    let start = home.last_lsn().get();
    let mut winner = renewal(&home, subject);
    winner
        .put(subject, LABEL, vec![text("winner"), Value::Int(1)])
        .unwrap();
    let won = enqueue(&home, winner);
    let cas = enqueue(&home, renewal(&home, subject));
    let mut dependent = home.begin(MAIN, None).unwrap();
    dependent.get(subject, LABEL).unwrap();
    let stale = label(&mut dependent, "stale", 1);
    let read = enqueue(&home, dependent);
    let mut denied = home.begin(MAIN, Some(reader.into())).unwrap();
    let hidden = label(&mut denied, "denied", 0);
    assert!(matches!(
        home.commit(denied),
        CommitOutcome::ProvenNoEffect(Error::Authz(_))
    ));
    let slot = Arc::new(ObservationRevision::new("health", subject, 1));
    let mut observed = home.begin(MAIN, None).unwrap();
    observed
        .require_observation(&slot, Timestamp::from_unix_micros(3_000_000))
        .unwrap();
    let expired = label(&mut observed, "expired", 0);
    let observation = enqueue(&home, observed);
    slot.advance(2).unwrap();
    let mut last = home.begin(MAIN, None).unwrap();
    let valid = label(&mut last, "valid", 0);
    let last = enqueue(&home, last);
    gate.release();
    assert!(lead.finish("leader").is_committed());
    assert_eq!(won.finish("first").into_result().unwrap().lsn(), start + 1);
    for loser in [cas, read] {
        assert!(matches!(
            loser.finish("conflict"),
            CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ReadSetChanged))
        ));
    }
    assert!(matches!(
        observation.finish("stale observation"),
        CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ObservationUnavailable))
    ));
    assert_eq!(last.finish("last").into_result().unwrap().lsn(), start + 2);
    let view = home.view(MAIN, reader, None).unwrap();
    for id in [stale, hidden, expired] {
        assert!(!view.exists(id).unwrap());
    }
    assert!(view.exists(valid).unwrap());
    assert_eq!(view.lease(subject).unwrap().unwrap().revision, 2);
}

#[test]
fn time_fences_include_the_wait_for_the_previous_manifest() {
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&RamDisk::new(), Gated::Manifest, &gate);
    let time = clock();
    let home = Home::open_shared(media, schema(), config(&time)).unwrap().0;
    let subject = fixture(&home)[0];
    let actor = principal(5);
    admit(&home, actor, SCOPE, &[Ability::Read]);
    home.act(MAIN, |tx| {
        tx.grant(
            &Grant::allow(
                principal(73),
                actor,
                Rights::of(&[Ability::Write]),
                GrantTarget::Scope(SCOPE),
            )
            .expiring_at(Timestamp::from_unix_micros(4_000_000)),
        )
    })
    .unwrap();
    let lead = pause(&home, &gate);
    let start = home.last_lsn();
    let lease = enqueue(&home, renewal(&home, subject));
    let mut tx = home.begin(MAIN, Some(actor.into())).unwrap();
    tx.put(subject, LABEL, vec![text("late"), Value::Int(1)])
        .unwrap();
    let write = enqueue(&home, tx);
    time.advance(Duration::from_secs(5)).unwrap();
    gate.release();
    assert!(lead.finish("leader").is_committed());
    assert!(matches!(
        lease.finish("expired renewal"),
        CommitOutcome::ProvenNoEffect(Error::LeaseChanged)
    ));
    assert!(matches!(
        write.finish("expired write"),
        CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ReadSetChanged))
    ));
    assert_eq!(home.last_lsn(), start);
}

#[test]
fn failed_flush_never_publishes_a_head_or_wake_and_recovery_decides_the_suffix() {
    use worth_store::{SharedCachePool, StorageBudgetEnvelope};

    let too_large = Storage::TooLarge { bytes: 2, limit: 1 };
    for (op, fault) in [
        (MediaOp::Append, Storage::WriterLocked),
        (MediaOp::Append, Storage::Crashed),
        (MediaOp::Append, too_large.clone()),
        (MediaOp::Sync, Storage::Crashed),
        (MediaOp::AtomicReplace, Storage::Crashed),
        (MediaOp::AtomicReplace, too_large),
    ] {
        let gate = Arc::new(Gate::default());
        let disk = RamDisk::new();
        let media = GatedMedia::new(&disk, Gated::Manifest, &gate);
        let mut cfg = config(&clock());
        if op == MediaOp::Append && matches!(fault, Storage::TooLarge { .. }) {
            // Force the assigned batch to spill inside commit_batch itself.
            let budget = StorageBudgetEnvelope::new(64 << 20, 16 << 20, 16 << 20, 0).unwrap();
            cfg = cfg.cache_pool(SharedCachePool::new(budget));
        }
        let home = Home::open_shared(media.clone(), schema(), cfg).unwrap().0;
        let subject = fixture(&home)[0];
        let head = home.branch(MAIN).unwrap().head();
        let watch = home.subscribe(MAIN, principal(1)).unwrap();
        let lead = pause(&home, &gate);
        let renew = enqueue(&home, renewal(&home, subject));
        let mut tx = home.begin(MAIN, None).unwrap();
        let id = label(&mut tx, "batch", 0);
        let edit = enqueue(&home, tx);
        media.fail_next(op, fault.clone());
        gate.release();
        assert!(lead.finish("leader").is_committed());
        for worker in [renew, edit] {
            assert!(
                matches!(worker.finish("failed batch"), CommitOutcome::Indeterminate(Error::Store(error)) if error == fault)
            );
        }
        assert_eq!(home.branch(MAIN).unwrap().head(), head);
        assert!(matches!(
            home.view(MAIN, principal(1), None),
            Err(Error::Poisoned)
        ));
        assert!(told(&watch).0.is_empty());
        drop(watch);
        disk.crash();
        drop(home);
        drop(media);
        let (again, _) = Home::open(RamMedia::new(&disk), schema(), config(&clock())).unwrap();
        // A lost manifest reply cannot undo bytes the WAL already synced.
        let synced = op == MediaOp::AtomicReplace;
        let view = again.view(MAIN, principal(1), None).unwrap();
        assert_eq!(view.exists(id).unwrap(), synced);
        assert_eq!(
            view.lease(subject).unwrap().unwrap().revision,
            if synced { 2 } else { 1 }
        );
    }
}
