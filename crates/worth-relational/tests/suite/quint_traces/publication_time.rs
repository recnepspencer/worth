//! The same 5/10/7 wall readings with and without a covering WAL write.
use super::super::{
    emergency_elevation::SetClock,
    fixture::{principal, schema},
};
use super::{int, itf, labelled, same_as_committed, string, ConflictReason, Error, Home, MAIN};
use std::sync::{atomic::AtomicI64, Arc};
use worth_id::HomeId;
use worth_relational::{HomeConfig, ObservationRevision};
use worth_store::{RamDisk, RamMedia, Store, StoreConfig};
use worth_value::Timestamp;

fn open(disk: &RamDisk, time: &Arc<SetClock>) -> Home {
    let cfg = HomeConfig::new(HomeId::from_bytes([19; 16]), time.clone());
    Home::open(RamMedia::new(disk), schema(), cfg).unwrap().0
}

#[test]
fn publication_time_tracks_only_covered_samples_across_crashes() {
    let disk = RamDisk::new();
    let time = Arc::new(SetClock(AtomicI64::new(5)));
    let home = open(&disk, &time);
    let mut states = Vec::new();
    let mut record = |op: &str, at: i64, renewed: bool| {
        states.push(vec![
            ("op", string(op)),
            ("at", int(at)),
            ("renewed", renewed.to_string()),
        ]);
    };
    let read = |home: &Home| home.clock().unwrap().unix_micros();
    let before = read(&home);
    record("start", before, false);
    time.shift(5);
    record("wait", before, false);
    record("read", read(&home), false);
    time.shift(-3);
    assert_eq!(read(&home), 10);
    record("rollback", read(&home), false);
    drop(home);
    disk.crash();
    let home = open(&disk, &time);
    let before = read(&home);
    assert_eq!(before, 7);
    record("crash", before, false);
    let mut tx = home.begin(MAIN, None).unwrap();
    let revision = Arc::new(ObservationRevision::new("position", principal(1), 1));
    tx.require_observation(&revision, Timestamp::from_unix_micros(10))
        .unwrap();
    time.shift(3);
    record("wait", before, false);
    let result = home.commit(tx).into_result();
    assert!(matches!(
        result,
        Err(Error::Conflict(ConflictReason::ObservationUnavailable))
    ));
    record("renew", read(&home), result.is_ok());
    labelled(&home, "covered", 1);
    record("cover", read(&home), false);
    drop(home);
    disk.crash();
    time.shift(-3);
    let home = open(&disk, &time);
    assert_eq!(read(&home), 10);
    record("crash", read(&home), false);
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
