//! The same 5/10/7 wall readings with and without a covering WAL write.
use super::super::{
    effect_ledger,
    emergency_elevation::SetClock,
    fixture::{admit, principal, schema, SCOPE},
};
use super::{int, itf, labelled, same_as_committed, string, ConflictReason, Error, Home, MAIN};
use std::sync::{atomic::AtomicI64, Arc};
use std::{sync::Mutex, time::Duration};
use worth_authz::{Ability, GrantTarget};
use worth_home::HomeConfig;
use worth_home::{Dispatch, EffectDriver, Probe};
use worth_id::HomeId;
use worth_relational::ObservationRevision;
use worth_relational::{DriverOutcome, EffectIntent, EffectRetry, EffectState, ReconcileOutcome};
use worth_store::{RamDisk, RamMedia, Store, StoreConfig};
use worth_value::Timestamp;

fn open(disk: &RamDisk, time: &Arc<SetClock>) -> Home {
    let lease = Duration::from_micros(5);
    let retry = EffectRetry::new(lease, lease, 1, 1, lease, lease).unwrap();
    let cfg = HomeConfig::new(HomeId::from_bytes([19; 16]), time.clone()).effect_retry(retry);
    Home::open(RamMedia::new(disk), schema(), cfg).unwrap().0
}

struct Driver<'a> {
    home: &'a Home,
    id: u64,
    reservation: Mutex<Option<i64>>,
}

impl EffectDriver for Driver<'_> {
    fn dispatch(&self, send: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        // Observe the already installed flight from inside the first call.
        let row = self.home.effect(self.id).unwrap();
        let EffectState::InFlight {
            claim, lease_until, ..
        } = row.state()
        else {
            panic!("missing flight")
        };
        assert_eq!(claim, send.attempt().generation());
        assert_eq!(lease_until, 10);
        *self.reservation.lock().unwrap() = Some(self.home.clock().unwrap().unix_micros());
        DriverOutcome::Completed
    }

    fn reconcile(&self, _: &Probe<'_>) -> ReconcileOutcome {
        panic!("unexpected probe")
    }
}

#[test]
fn publication_time_tracks_only_covered_samples_across_crashes() {
    let disk = RamDisk::new();
    let time = Arc::new(SetClock(AtomicI64::new(5)));
    let home = open(&disk, &time);
    let mut states = Vec::new();
    let mut record =
        |op: &str, at: i64, renewed: bool, installs: i64, reply: &str, permit: bool, sent: bool| {
            states.push(vec![
                ("op", string(op)),
                ("at", int(at)),
                ("renewed", renewed.to_string()),
                ("installs", int(installs)),
                ("reply", string(reply)),
                ("permit", permit.to_string()),
                ("sent", sent.to_string()),
            ]);
        };
    let read = |home: &Home| home.clock().unwrap().unix_micros();
    let before = read(&home);
    record("start", before, false, 0, "", false, false);
    let id = effect_ledger::enqueue(&home, 25);
    let driver = Driver {
        home: &home,
        id,
        reservation: Mutex::default(),
    };
    let report = home.drive_effects(&driver, 1).unwrap();
    let reservation = driver.reservation.into_inner().unwrap();
    record(
        "reserve",
        reservation.unwrap(),
        false,
        0,
        "",
        reservation.is_some(),
        false,
    );
    record(
        "handoff",
        read(&home),
        false,
        0,
        "",
        false,
        report.dispatched == 1,
    );
    let who = principal(54);
    let grant = admit(&home, who, SCOPE, &[Ability::Read]);
    let row = labelled(&home, "visible", 1);
    let mut reply = "";
    let mut installs = 0;
    for op in ["install", "revoke"] {
        let view = home.view(MAIN, who, None).unwrap();
        assert!(view.exists(row).unwrap());
        let start = home.last_lsn().get();
        if op == "install" {
            labelled(&home, "unrelated", 1);
        } else {
            home.act(MAIN, |tx| tx.revoke(GrantTarget::Scope(SCOPE), grant))
                .unwrap();
        }
        let written = || i64::try_from(home.last_lsn().get() - start).unwrap();
        record(op, read(&home), false, written(), "", false, false);
        let fence = worth_home::ReleaseFence::Views(&[&view]);
        reply = match home.release_after(fence, None, || Ok::<_, Error>(())) {
            Ok(()) => "executed",
            Err(Error::ReleaseUnavailable) => "withheld",
            Err(failed) => panic!("{failed}"),
        };
        installs = written();
        record("reply", read(&home), false, installs, reply, false, false);
    }
    time.shift(5);
    record("wait", before, false, installs, reply, false, false);
    record("read", read(&home), false, installs, reply, false, false);
    time.shift(-3);
    assert_eq!(read(&home), 10);
    record(
        "rollback",
        read(&home),
        false,
        installs,
        reply,
        false,
        false,
    );
    drop(home);
    disk.crash();
    let home = open(&disk, &time);
    let before = read(&home);
    assert_eq!(before, 7);
    record("crash", before, false, installs, reply, false, false);
    let mut tx = home.begin(MAIN, None).unwrap();
    let revision = Arc::new(ObservationRevision::new("position", principal(1), 1));
    tx.require_observation(&revision, Timestamp::from_unix_micros(10))
        .unwrap();
    time.shift(3);
    record("wait", before, false, installs, reply, false, false);
    let result = home.commit(tx).into_result();
    assert!(matches!(
        result,
        Err(Error::Conflict(ConflictReason::ObservationUnavailable))
    ));
    record(
        "renew",
        read(&home),
        result.is_ok(),
        installs,
        reply,
        false,
        false,
    );
    labelled(&home, "covered", 1);
    record("cover", read(&home), false, installs, reply, false, false);
    drop(home);
    disk.crash();
    time.shift(-3);
    let home = open(&disk, &time);
    assert_eq!(read(&home), 10);
    record("crash", read(&home), false, installs, reply, false, false);
    same_as_committed(
        "relational/publication_time.itf.json",
        include_str!("../../../../../proofs/quint/relational/publication_time.itf.json"),
        &itf(&states),
    );
}

#[test]
fn finishing_the_incarnation_changes_only_the_canonical_signed_clock() {
    let encode = |at| {
        let disk = RamDisk::new();
        let time = Arc::new(SetClock(AtomicI64::new(at)));
        let home = open(&disk, &time);
        let id = home.home_id();
        drop(home);
        let (_, log) = Store::open(RamMedia::new(&disk), StoreConfig::new(id)).unwrap();
        log.records()[0].payload().to_vec()
    };
    let mut canonical = encode(0);
    for at in [i64::MIN, -1, 0, 1, i64::MAX] {
        canonical[8..16].copy_from_slice(&at.to_le_bytes());
        assert_eq!(encode(at), canonical);
    }
}
