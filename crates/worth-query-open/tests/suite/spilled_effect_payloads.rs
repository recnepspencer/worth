//! An effect's payload is a field of its ledger row like any other: one
//! long enough to spill is kept in the blob store with the commit that
//! sends it. A home backs it up, replays it, reopens it cold, drives it
//! and keeps it while its ledger row lives, and an independent copy
//! carries it.

use std::sync::{Arc, Mutex};
use worth_query_ops::EffectState;

use worth_query_host::{Acted, Home, HomeId, RawBytes, Run};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia, RecoveryLimits};
use worth_query_ops::{
    ArchivePlan, BackupArchive, BackupRequest, Dispatch, DriverOutcome, EffectDriver, EffectIntent,
    EffectPayload, Probe, ReclaimLimits, ReconcileOutcome,
};

use super::directory_open::in_directory;
use super::effects_and_schedules::{
    enroll, ticket, LongEffect, Ops, OpsHooks, OpsNotifyOp, SendEffect,
};
use super::fixture::{clock, HOME};

/// Long enough to spill, and patterned so a shifted read would show.
fn payload() -> RawBytes {
    let bytes = (0..40_000u32).map(|i| (i % 251) as u8).collect::<Vec<_>>();
    RawBytes::try_new(bytes).unwrap()
}

fn long_effect() -> LongEffect {
    LongEffect { body: payload() }
}

fn long_intent() -> EffectIntent {
    let encoded = worth_query_decl::lowering::encode_column(&long_effect()).unwrap();
    EffectIntent {
        destination: 7,
        operation: 1,
        payload: EffectPayload::Inline(RawBytes::try_new(encoded.into_vec()).unwrap()),
        max_sends: None,
    }
}

fn config(clock: &Arc<ManualClock>) -> HomeConfig {
    HomeConfig::new(HOME, clock.clone(), CursorKey::new([7; 32]))
}

fn open(disk: &RamDisk, clock: &Arc<ManualClock>) -> Home<Ops> {
    worth_query_open::HomeBuilder::<Ops>::new(RamMedia::new(disk), config(clock))
        .provide(OpsHooks::default())
        .open()
        .unwrap()
        .0
}

/// The home of `disk` reopened, after a checkpoint when `cold`.
fn reopen(disk: &RamDisk, clock: &Arc<ManualClock>, home: Home<Ops>, cold: bool) -> Home<Ops> {
    if cold {
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    }
    home.close().unwrap();
    drop(home);
    open(disk, clock)
}

/// The ledger's one effect, read every way the ledger lends it.
fn ledgered(ledger: &Home<Ops>) -> (u64, EffectIntent) {
    let due = worth_query_ops::OpsHome::new(ledger)
        .due_effects(8)
        .unwrap();
    let [record] = due.as_slice() else {
        panic!("one effect is due: {due:?}");
    };
    assert_eq!(
        worth_query_ops::OpsHome::new(ledger)
            .effect(record.id())
            .unwrap()
            .intent(),
        record.intent()
    );
    (record.id(), record.intent().clone())
}

/// A provider that accepts what it is sent, keeping each intent.
#[derive(Default)]
struct Provider(Mutex<Vec<EffectIntent>>);

impl EffectDriver for Provider {
    fn dispatch(&self, _: &Dispatch<'_>, intent: &EffectIntent) -> DriverOutcome {
        self.0.lock().unwrap().push(intent.clone());
        DriverOutcome::Completed
    }

    fn reconcile(&self, _: &Probe<'_>) -> ReconcileOutcome {
        panic!("a completed send is never asked after");
    }
}

fn sweep(home: &Home<Ops>) -> u64 {
    let report =
        worth_query_ops::OpsHome::new(home).reclaim_within_budget(ReclaimLimits::UNBOUNDED);
    report.unwrap().objects_removed
}

#[test]
fn a_long_effect_payload_survives_backup_replay_cold_reopen_driving_and_reclamation() {
    in_directory("spilled-effect", |path| {
        let (disk, clock) = (RamDisk::new(), clock());
        let release = worth_query_open::HomeBuilder::<Ops>::new(
            RamMedia::new(&RamDisk::new()),
            config(&clock),
        )
        .installed_release([1; 32])
        .unwrap();
        let home = open(&disk, &clock);
        let session = home.session(enroll(&home, "oncall")).unwrap();
        let _row = ticket(&session);
        session
            .act(Run::fresh(SendEffect::one(
                OpsNotifyOp::SendPatternedLongEffect { len: 40_000 },
            )))
            .and_then(Acted::executed)
            .unwrap();
        drop(session);
        let (id, sent) = ledgered(&home);
        assert_eq!(sent, long_intent(), "read back live");
        assert_eq!(sweep(&home), 0, "the unsealed commit holds its payload");

        // The blob is written with its commit, so a backup finds it.
        let limits = RecoveryLimits::default();
        let request = BackupRequest {
            attempt: [3; 32],
            deployment: [1; 32],
            limits,
        };
        let mut archive = BackupArchive::create(path).unwrap();
        let receipt = worth_query_ops::OpsHome::new(&home)
            .backup(&mut archive, request)
            .unwrap();
        let verified = archive.verify(receipt.id, limits).unwrap();
        let report = verified.inspect(&release, limits).unwrap();
        assert_eq!(report.cut, receipt.cut);
        drop(verified);
        drop(archive);

        let home = reopen(&disk, &clock, home, false);
        assert_eq!(ledgered(&home), (id, long_intent()), "replayed");
        let home = reopen(&disk, &clock, home, true);
        assert_eq!(ledgered(&home), (id, long_intent()), "cold");
        let provider = Provider::default();
        let driven = worth_query_ops::OpsHome::new(&home)
            .drive_effects(&provider, 1)
            .unwrap();
        assert_eq!(driven.dispatched, 1);
        assert_eq!(*provider.0.lock().unwrap(), [long_intent()]);
        let record = worth_query_ops::OpsHome::new(&home).effect(id).unwrap();
        assert_eq!(record.state(), EffectState::Completed);
        assert_eq!(record.intent(), &long_intent());

        // A ledger row lives on once settled, and so does its payload.
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        assert_eq!(sweep(&home), 0, "the ledger row still reads its payload");
        let home = reopen(&disk, &clock, home, true);
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .effect(id)
                .unwrap()
                .intent(),
            &long_intent()
        );
        let copy = HomeConfig::new(
            HomeId::from_bytes([55; 16]),
            clock.clone(),
            CursorKey::new([5; 32]),
        );
        let (copy, _) = worth_query_ops::OpsHome::new(&home)
            .environment_fork(RamMedia::new(&RamDisk::new()), copy)
            .unwrap();
        worth_query_ops::OpsHome::new(&copy).checkpoint().unwrap();
        assert_eq!(sweep(&copy), 0, "the copy reads its payload");
    });
}

#[test]
fn an_archived_range_carries_the_long_payload_an_effect_sends_in_it() {
    in_directory("spilled-effect-range", |path| {
        let clock = clock();
        let builder = worth_query_open::HomeBuilder::<Ops>::new(
            RamMedia::new(&RamDisk::new()),
            config(&clock),
        )
        .provide(OpsHooks::default());
        let release = builder.installed_release([1; 32]).unwrap();
        let (home, _) = builder.open().unwrap();
        let session = home.session(enroll(&home, "oncall")).unwrap();
        let _row = ticket(&session);
        let limits = RecoveryLimits::default();
        let plan = ArchivePlan {
            archive_id: [8; 32],
            request: BackupRequest {
                attempt: [5; 32],
                deployment: [1; 32],
                limits,
            },
            hold_bytes_cap: 1 << 24,
            max_frames_per_range: 16,
        };
        let mut archive = BackupArchive::create(path).unwrap();
        let storage = &home;
        let base = worth_query_ops::OpsHome::new(storage)
            .start_archive(&mut archive, plan)
            .unwrap();
        worth_query_ops::OpsHome::new(storage)
            .activate_archive(&base)
            .unwrap();
        session
            .act(Run::fresh(SendEffect::one(
                OpsNotifyOp::SendPatternedLongEffect { len: 40_000 },
            )))
            .and_then(Acted::executed)
            .unwrap();
        let tip = worth_query_ops::OpsHome::new(storage)
            .archive_step(&mut archive, 16)
            .unwrap()
            .acknowledged
            .unwrap();
        drop(session);
        drop(home);
        let coverage = archive.coverage(tip, limits).unwrap();
        let prefix = coverage.select(coverage.at_lsn(tip.through()).unwrap());
        let report = prefix.unwrap().inspect(&release, limits).unwrap();
        assert_eq!(report.effects.pending, 1);
        assert_eq!(report.blobs, 1, "the range keeps the payload's blob");
    });
}
