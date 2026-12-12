//! The source's retained index against an independent fold of every payload.
use super::*;
use worth_id::{AuditStream, CommitSeq, RecoveryEpoch, Stamp};
use worth_store::{Commit, Lsn, ReplicaPoint};

fn fold(prior: &ReplicaPoint, epoch: u32, payload: &[u8]) -> ReplicaPoint {
    let lsn = prior.lsn() + 1;
    let stamp = Stamp::new(RecoveryEpoch::new(epoch), CommitSeq::new(lsn));
    let digest =
        AuditStream::new(home(1), [0; 32], [0; 32]).link(prior.prefix_digest(), stamp, 1, payload);
    let mut b = lsn.to_le_bytes().to_vec();
    b.extend(epoch.to_le_bytes());
    b.extend(digest);
    ReplicaPoint::from_bytes(&b).unwrap()
}

#[test]
fn checkpoints_loans_and_reopens_preserve_every_retained_point() {
    for seed in 1..60 {
        let mut rng = crate::Seed::new(seed);
        let disk = RamDisk::new();
        let cfg = || config(1).with_segment_bytes(4096);
        let (mut store, _) = open_ram(&disk, cfg());
        let mut points = vec![ReplicaPoint::default()];
        let mut covered = 0;
        for _ in 0..120 {
            match rng.below(10) {
                0..=6 => {
                    let len = rng.below(1800) as usize;
                    let body = rng.bytes(len);
                    let epoch = store.epoch().get();
                    store
                        .commit(&body, Durability::StrictFullSync, ())
                        .unwrap()
                        .durable()
                        .unwrap();
                    points.push(fold(points.last().unwrap(), epoch, &body));
                }
                7 => {
                    let last = store.last_lsn().get();
                    covered += rng.below(last - covered + 1);
                    let loan = (last > covered && rng.below(2) == 0)
                        .then(|| store.read_durable_range(last - 1, last));
                    store.checkpoint(&[], Lsn::new(covered)).unwrap();
                    let held = loan.is_some();
                    drop(loan);
                    if covered == last && last > 0 && !held {
                        // A retired point is gone from the index too.
                        assert!(matches!(
                            store.match_replica(points[covered as usize - 1]),
                            Err(Error::OutsideCoverage)
                        ));
                    }
                }
                _ => {
                    drop(store);
                    if rng.below(2) == 0 {
                        disk.crash();
                    }
                    store = open_ram(&disk, cfg()).0;
                }
            }
            let mut retained = false;
            for p in &points {
                match store.match_replica(*p) {
                    Ok(m) => {
                        assert_eq!(m.point(), *p);
                        retained = true;
                    }
                    Err(Error::OutsideCoverage) => assert!(!retained && p.lsn() < covered),
                    Err(e) => panic!("seed {seed} {p:?} {e:?}"),
                }
            }
            assert!(retained);
        }
    }
}

#[test]
fn an_assigned_but_unsynced_position_confirms_nothing() {
    let (store, _) = open_ram(&RamDisk::new(), config(1));
    append(&store, 1);
    let synced = fold(&ReplicaPoint::default(), store.epoch().get(), &[0; 1200]);
    let pending = store.commit(b"tail", Durability::MemoryOnly, ()).unwrap();
    let claim = fold(&synced, store.epoch().get(), b"tail");
    assert_eq!(store.match_replica(synced).unwrap().point(), synced);
    assert!(matches!(
        store.match_replica(claim),
        Err(Error::ArchiveDiverged)
    ));
    let Commit::Pending(_held) = pending else {
        panic!("a memory-only commit stays in the tail");
    };
    append(&store, 1);
    assert_eq!(store.match_replica(claim).unwrap().point(), claim);
}

#[test]
fn a_lost_retained_log_below_the_checkpoint_is_refused_before_repair() {
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, config(1));
    append(&store, 2);
    // The loan keeps the covered segment, so the index still starts at zero.
    let loan = store.read_durable_range(0, 1).unwrap();
    store.checkpoint(&[], store.last_lsn()).unwrap();
    drop(loan);
    drop(store);
    let media = RamMedia::new(&disk);
    for segment in media.list("wal").unwrap() {
        media.remove(&format!("wal/{segment}")).unwrap();
    }
    media.sync_namespace("wal").unwrap();
    drop(media);
    let manifest = disk.contents("manifest");
    assert!(matches!(
        Store::open(RamMedia::new(&disk), config(1)),
        Err(Error::Corrupt { .. })
    ));
    assert_eq!(disk.contents("manifest"), manifest);
}
