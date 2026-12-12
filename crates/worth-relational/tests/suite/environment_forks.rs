//! An environment fork is safe to point at real providers: it sends under
//! idempotency keys of its own home, starts inert so nothing it enqueues
//! leaves it until it is opted in, and is copied while every branch of its
//! parent keeps committing.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use worth_id::HomeId;
use worth_relational::{
    no_note, DriverOutcome, DurabilityPolicy, EffectDriver, EffectIntent, EffectPosture,
    EffectState, Error, Home, HomeConfig, IdempotencyKey, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::{Clock, ManualClock, MonotonicInstant, Timestamp};

use super::effect_ledger::{intent, provider};
use super::fixture::{clock, config, home, label, on, schema};
use super::gates::{spawn, Gate, Gated, GatedMedia};

/// An environment fork of `home` on a fresh disk under its own home id.
fn environment(home: &Home) -> Home {
    let config = HomeConfig::new(HomeId::from_bytes([8; 16]), clock());
    home.environment_fork(Arc::new(RamMedia::new(&RamDisk::new())), config)
        .unwrap()
        .0
}

/// Enqueues effect `operation` (bound for destination 3) on `MAIN`.
fn enqueue(home: &Home, operation: u64) -> u64 {
    home.act(MAIN, |tx| {
        label(tx, &format!("op{operation}"), 1);
        tx.enqueue_effect(intent(operation));
        Ok(())
    })
    .unwrap()
    .1
    .effects()[0]
}

/// Counts every question put to the provider, dispatch or reconcile.
#[derive(Default)]
struct Asked {
    calls: AtomicUsize,
    before_call: Arc<Gate>,
}

impl EffectDriver for Asked {
    fn dispatch(&self, _: &IdempotencyKey, _: &EffectIntent) -> DriverOutcome {
        self.before_call.pass();
        self.calls.fetch_add(1, Ordering::SeqCst);
        DriverOutcome::Uncertain
    }

    fn reconcile(&self, _: &IdempotencyKey) -> DriverOutcome {
        self.before_call.pass();
        self.calls.fetch_add(1, Ordering::SeqCst);
        DriverOutcome::Completed
    }
}

#[test]
fn a_fork_never_asks_a_provider_about_an_uncertain_effect_it_inherited() {
    let parent = home();
    let effect = enqueue(&parent, 1);
    parent.drive_effects(&Asked::default(), 10).unwrap();
    assert_eq!(
        parent.effect(effect).unwrap().state(),
        EffectState::Uncertain
    );
    let fork = environment(&parent);
    let asked = Asked::default();
    // Neither while inert nor once live: the parent sent it, not the fork.
    for posture in [EffectPosture::Inert, EffectPosture::Live] {
        fork.set_effect_posture(posture).unwrap();
        let report = fork.drive_effects(&asked, 10).unwrap();
        assert_eq!((report.dispatched, report.reconciled), (0, 0));
    }
    assert_eq!(asked.calls.load(Ordering::SeqCst), 0, "no provider call");
    assert_eq!(fork.effect(effect).unwrap().state(), EffectState::Uncertain);
}

#[test]
fn a_fork_and_its_parent_send_one_intent_under_distinct_keys() {
    let parent = home();
    let fork = environment(&parent);
    fork.set_effect_posture(EffectPosture::Live).unwrap();
    enqueue(&parent, 1);
    enqueue(&fork, 1);
    let (by_parent, by_fork) = (
        provider(DriverOutcome::Completed),
        provider(DriverOutcome::Completed),
    );
    parent.drive_effects(&by_parent, 10).unwrap();
    fork.drive_effects(&by_fork, 10).unwrap();
    let parent_key = by_parent.sent.lock().unwrap()[0];
    let fork_key = by_fork.sent.lock().unwrap()[0];
    assert_eq!(parent_key, intent(1).key(parent.store().home()));
    assert_eq!(fork_key, intent(1).key(fork.store().home()));
    assert_ne!(parent_key, fork_key, "one intent, two homes, two keys");
}

#[test]
fn an_environment_fork_under_its_parent_home_id_is_refused() {
    let parent = home();
    let home = parent.store().home();
    let refused = parent
        .environment_fork(
            Arc::new(RamMedia::new(&RamDisk::new())),
            HomeConfig::new(home, clock()),
        )
        .map(drop)
        .unwrap_err();
    assert_eq!(refused, Error::EnvironmentForkSharesHome { home });
    assert_eq!(refused.spec().code, "REL_ENVIRONMENT_FORK_SHARES_HOME");
}

#[test]
fn an_effect_enqueued_in_an_inert_fork_is_held_until_the_fork_opts_in() {
    let parent = home();
    let fork = environment(&parent);
    assert_eq!(parent.effect_posture().unwrap(), EffectPosture::Live);
    assert_eq!(fork.effect_posture().unwrap(), EffectPosture::Inert);
    let effect = enqueue(&fork, 1);
    let driver = provider(DriverOutcome::Completed);
    assert_eq!(fork.drive_effects(&driver, 10).unwrap().dispatched, 0);
    assert!(driver.sent.lock().unwrap().is_empty());
    assert_eq!(fork.effect(effect).unwrap().state(), EffectState::Pending);
    let held = fork.claim_effect(effect).unwrap_err();
    assert_eq!(held, Error::EffectDispatchHeld { effect });
    assert_eq!(held.spec().code, "REL_EFFECT_DISPATCH_HELD");
    // A scope that leaves the effect's destination out still holds it.
    fork.set_effect_posture(EffectPosture::Scoped(BTreeSet::from([4])))
        .unwrap();
    assert_eq!(fork.drive_effects(&driver, 10).unwrap().dispatched, 0);
    fork.set_effect_posture(EffectPosture::Scoped(BTreeSet::from([3])))
        .unwrap();
    assert_eq!(fork.drive_effects(&driver, 10).unwrap().dispatched, 1);
    assert_eq!(fork.effect(effect).unwrap().state(), EffectState::Completed);
}

struct GatedClock {
    time: Arc<ManualClock>,
    gate: Arc<Gate>,
}

impl Clock for GatedClock {
    fn monotonic(&self) -> MonotonicInstant {
        self.time.monotonic()
    }

    fn wall(&self) -> Result<Timestamp, worth_value::Error> {
        self.gate.pass();
        self.time.wall()
    }
}

#[test]
fn a_durable_claim_losing_posture_or_lease_before_dispatch_returns_to_pending() {
    for posture in [EffectPosture::Inert, EffectPosture::Live] {
        let sync = Arc::new(Gate::default());
        let media = GatedMedia::new(&RamDisk::new(), Gated::WalSync, &sync);
        let asked = Arc::new(Asked::default());
        // If the driver skips the lease check, stop at provider entry
        // instead, before settlement can take the writer lock.
        let clock = Arc::new(GatedClock {
            time: clock(),
            gate: asked.before_call.clone(),
        });
        let config =
            HomeConfig::new(HomeId::from_bytes([9; 16]), clock.clone()).effect_lease_micros(1);
        let home = Home::open_shared(media, schema(), config).unwrap().0;
        let effect = enqueue(&home, 1);
        sync.arm();
        let driving = {
            let home = home.clone();
            let asked = asked.clone();
            spawn(move || home.drive_effects(&*asked, 1))
        };
        sync.await_parked();
        assert_eq!(asked.calls.load(Ordering::SeqCst), 0);
        // Both writes need the WAL. Hand off to the lease check so the
        // posture write can finish while the driver is still paused.
        clock.gate.arm();
        sync.release();
        clock.gate.await_parked();
        assert!(matches!(
            home.effect(effect).unwrap().state(),
            EffectState::InFlight { .. }
        ));
        if posture == EffectPosture::Inert {
            home.set_effect_posture(EffectPosture::Inert).unwrap();
        } else {
            clock.time.advance(Duration::from_micros(1)).unwrap();
        }
        assert_eq!(home.effect_posture().unwrap(), posture);
        clock.gate.release();
        let report = driving.finish("dispatch after claim durability").unwrap();
        assert_eq!(asked.calls.load(Ordering::SeqCst), 0, "no provider call");
        assert_eq!(report.dispatched, 0);
        assert_eq!(home.effect(effect).unwrap().state(), EffectState::Pending);
    }
}

#[test]
fn an_inert_posture_survives_a_reopen_of_the_fork() {
    let parent = home();
    let disk = RamDisk::new();
    let clock = clock();
    let config = HomeConfig::new(HomeId::from_bytes([8; 16]), clock.clone());
    let (fork, _) = parent
        .environment_fork(Arc::new(RamMedia::new(&disk)), config.clone())
        .unwrap();
    fork.close(worth_relational::no_record).unwrap();
    drop(fork);
    let reopened = Home::open(RamMedia::new(&disk), parent.schema().clone(), config)
        .unwrap()
        .0;
    assert_eq!(reopened.effect_posture().unwrap(), EffectPosture::Inert);
}

#[test]
fn branches_of_the_parent_commit_while_an_environment_fork_is_mid_copy() {
    let parent = home();
    let branch = parent
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    on(&parent, branch, "before");
    let gate = Arc::new(Gate::default());
    let target = GatedMedia::new(&RamDisk::new(), Gated::PageWrite, &gate);
    gate.arm();
    let mut forking = {
        let parent = parent.clone();
        let config = HomeConfig::new(HomeId::from_bytes([8; 16]), clock());
        spawn(move || parent.environment_fork(target, config).map(drop))
    };
    gate.await_parked();
    let committed = {
        let parent = parent.clone();
        spawn(move || {
            (0..8)
                .map(|n| on(&parent, branch, &format!("during{n}")))
                .chain((0..8).map(|n| on(&parent, MAIN, &format!("main{n}"))))
                .collect::<Vec<_>>()
        })
    }
    .finish("commits during an environment fork's copy");
    assert_eq!(committed.len(), 16);
    assert!(!forking.finished(), "the fork is still copying");
    gate.release();
    forking.finish("the released environment fork").unwrap();
}

#[test]
fn a_fork_copied_while_a_durable_commit_awaits_its_sync_keeps_every_commit_it_copied() {
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&RamDisk::new(), Gated::WalSync, &gate);
    let parent = Home::open_shared(media, schema(), config(&clock()))
        .unwrap()
        .0;
    let durable = parent
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    let memory = parent
        .fork(MAIN, DurabilityPolicy::MemoryOnly, no_note)
        .unwrap();
    gate.arm();
    let mut syncing = {
        let parent = parent.clone();
        spawn(move || on(&parent, durable, "unsynced"))
    };
    gate.await_parked();
    // Shown past the unsynced commit: readers see a commit numbered after
    // one they cannot see yet, and the fork copies what readers see.
    let shown = on(&parent, memory, "shown");
    let fork = environment(&parent);
    assert!(!syncing.finished(), "the fork copied mid-sync");
    let forked = on(&fork, memory, "forked");
    fork.undo(memory, None).unwrap();
    let mut tx = fork.begin(memory, None).unwrap();
    assert!(
        tx.exists(shown).unwrap(),
        "the copied commit keeps its rows"
    );
    assert!(!tx.exists(forked).unwrap(), "and only its rows");
    drop(tx);
    gate.release();
    syncing.finish("the parent's durable commit");
}

#[test]
fn forks_copy_ledger_blobs_without_unreferenced_objects_or_staging_leases() {
    let parent = home();
    let source = parent.store().blobs();
    let bytes = b"provider payload";
    let id = source.put(bytes).unwrap();
    source.put(b"unreferenced").unwrap();
    let mut pending = source.writer().unwrap();
    pending.push(&vec![7; 70_000]).unwrap();
    pending.flush().unwrap();
    let payload = worth_value::BlobRef::new(
        id.to_bytes(),
        id.to_bytes(),
        bytes.len().try_into().unwrap(),
    );
    parent
        .act(MAIN, |tx| {
            let mut effect = intent(1);
            effect.payload = worth_relational::EffectPayload::Blob(payload);
            tx.enqueue_effect(effect);
            Ok(())
        })
        .unwrap();
    let fork = environment(&parent);
    let copied = fork.store().blobs();
    assert_eq!(copied.blob_ids(), [id]);
    assert_eq!(copied.read_all(id).unwrap(), bytes);
    assert_eq!(copied.chunk_digests(), [id.to_bytes()]);
    assert_eq!(copied.open_leases(), 0);
    pending.abort().unwrap();
}
