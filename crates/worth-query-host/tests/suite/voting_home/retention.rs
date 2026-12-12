use super::*;
use worth_query_host::{BackupArchive, BackupRequest, RecoveryLimits};

#[test]
fn pressure_stops_before_append_and_verified_tail_restores_space() {
    let world = World::build(Some(8192));
    let [a, b, c] = &world.nodes;
    let home = a.leader().unwrap();
    let path = std::env::temp_dir().join(format!("worth-quorum-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let mut dst = BackupArchive::create(&path).unwrap();
    let limits = RecoveryLimits::default();
    let base = home
        .storage()
        .backup(
            &mut dst,
            BackupRequest {
                attempt: [2; 32],
                deployment: [8; 32],
                limits,
            },
        )
        .unwrap();
    let tip = base.voter_tip([1; 32]).unwrap();
    let g = home.governance();
    let mut refused = false;
    for i in 0..100 {
        let before = a.status().unwrap().store;
        let result = g.register_principal(format!("writer-{i}").as_bytes());
        if let Err(error) = result {
            assert!(matches!(error, Error::ArchivePressure), "{error:?}");
            assert_eq!(a.status().unwrap().store.last_durable, before.committed);
            refused = true;
            break;
        }
    }
    assert!(refused);
    assert_eq!(c.status().unwrap().store.committed.lsn, 0);
    assert!(home.checkpoint().is_err());
    // A reservation is smaller than a principal registration. Consume
    // any remaining slack without assuming an encoded record size.
    for _ in 0..12 {
        world.clocks[0].advance(Duration::from_secs(3)).unwrap();
        if a.leader().is_err() {
            break;
        }
    }
    assert!(a.leader().is_err());
    assert!(a.status().unwrap().store.committed.lsn > base.cut.through);
    a.synchronize().unwrap();
    let previous = tip;
    let tip = a.archive_step(&mut dst, previous, limits).unwrap();
    b.confirm_archive(&dst, tip, limits).unwrap();
    c.confirm_archive(&dst, tip, limits).unwrap();
    home.checkpoint().unwrap();
    assert_eq!(a.archive_step(&mut dst, previous, limits).unwrap(), tip);
    a.synchronize().unwrap();
    assert_eq!(
        b.status().unwrap().store.snapshot_boundary.lsn,
        tip.through()
    );
    g.register_principal(b"room").unwrap();
    a.synchronize().unwrap();
    assert_eq!(
        c.status().unwrap().store.committed,
        a.status().unwrap().store.committed
    );
    drop(dst);
    std::fs::remove_dir_all(path).unwrap();
}
