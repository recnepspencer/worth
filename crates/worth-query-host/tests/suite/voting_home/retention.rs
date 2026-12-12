use super::*;
use worth_query_host::{BackupArchive, BackupRequest, RecoveryLimits};

#[test]
fn pressure_stops_before_append_and_verified_tail_restores_space() {
    let behind = Arc::new(AtomicBool::new(true));
    let lag = behind.clone();
    let world = World::network(Some(8192), move |_, j| {
        j != 2 || !lag.load(Ordering::Acquire)
    });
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
        world.clocks[0].advance(Duration::from_secs(15)).unwrap();
        if a.leader().is_err() {
            break;
        }
    }
    assert!(a.leader().is_err());
    assert!(a.status().unwrap().store.committed.lsn > base.cut.through);
    behind.store(false, Ordering::Release);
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

#[test]
fn archived_extension_allows_compacted_snapshot_rejoin() {
    let isolated = Arc::new(AtomicBool::new(false));
    let disconnected = isolated.clone();
    let lost = Arc::new(AtomicBool::new(false));
    let leader_down = lost.clone();
    let world = World::network(Some(1 << 20), move |i, j| {
        ((i != 2 && j != 2) || !disconnected.load(Ordering::Acquire))
            && ((i != 0 && j != 0) || !leader_down.load(Ordering::Acquire))
    });
    let [a, b, c] = &world.nodes;
    a.synchronize().unwrap();
    isolated.store(true, Ordering::Release);
    let home = a.leader().unwrap();
    let path = std::env::temp_dir().join(format!("worth-rejoin-{}", std::process::id()));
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
    c.confirm_archive(&dst, tip, limits).unwrap();
    let initial = c.status().unwrap().store;
    assert_eq!(initial.committed.lsn, 1);
    assert_eq!(initial.archived, Some(initial.committed));
    for i in 2..=20 {
        home.governance()
            .register_principal(format!("writer-{i}").as_bytes())
            .unwrap();
    }
    a.synchronize().unwrap();
    let tip = a.archive_step(&mut dst, tip, limits).unwrap();
    assert_eq!(tip.through(), 20);

    // A different history of the same Home, with the same member keys
    // and release, cannot use this chain to skip its own committed point.
    let other = World::build(Some(1 << 20));
    let [source, _, lagging] = &other.nodes;
    source
        .leader()
        .unwrap()
        .governance()
        .register_principal(b"different")
        .unwrap();
    source.synchronize().unwrap();
    let before = lagging.status().unwrap().store;
    assert_eq!(before.committed.lsn, 2);
    assert!(lagging.confirm_archive(&dst, tip, limits).is_err());
    assert_eq!(lagging.status().unwrap().store.archived, before.archived);

    b.confirm_archive(&dst, tip, limits).unwrap();
    home.checkpoint().unwrap();
    a.synchronize().unwrap();
    assert_eq!(c.status().unwrap().store.committed.lsn, 1);
    // The available archive now extends past the installed image.
    home.governance()
        .register_principal(b"after-compaction")
        .unwrap();
    let tip = a.archive_step(&mut dst, tip, limits).unwrap();
    assert_eq!(tip.through(), 21);
    let mut observations = Vec::new();
    let mut observe = |op: &str, accepted: bool| {
        let state = c.status().unwrap().store;
        let joined = state.snapshot_boundary.lsn == 20;
        let advanced = state.archived.unwrap().lsn == 20;
        let caught = state.committed.lsn >= 21;
        let progressed = state.committed.lsn > 21;
        observations.push(format!(r#"    {{ "op": "{op}", "accepted": {accepted}, "joined": {joined}, "advanced": {advanced}, "caught": {caught}, "progressed": {progressed} }}"#));
    };
    observe("start", false);
    isolated.store(false, Ordering::Release);
    let early = a.synchronize();
    observe("install", early.is_ok());
    assert!(early.is_err());
    assert_eq!(c.status().unwrap().store.committed.lsn, 1);
    let held = c.status().unwrap().store.archived;
    c.confirm_archive(&dst, tip, limits).unwrap();
    assert_eq!(c.status().unwrap().store.committed.lsn, 1);
    assert_eq!(c.status().unwrap().store.archived, held);
    observe("verify", true);
    a.synchronize().unwrap();
    observe("install", true);
    let joined = c.status().unwrap().store;
    assert_eq!(joined.snapshot_boundary.lsn, 20);
    assert_eq!(joined.committed, a.status().unwrap().store.committed);
    assert_eq!(joined.archived, Some(joined.snapshot_boundary));
    lost.store(true, Ordering::Release);
    world.elect(2);
    c.leader()
        .unwrap()
        .governance()
        .register_principal(b"rejoined")
        .unwrap();
    c.synchronize().unwrap();
    assert_eq!(
        b.status().unwrap().store.committed,
        c.status().unwrap().store.committed
    );
    observe("survive", true);
    let trace=format!("{{\n  \"#meta\": {{ \"format\": \"ITF\" }},\n  \"vars\": [\"op\",\"accepted\",\"joined\",\"advanced\",\"caught\",\"progressed\"],\n  \"states\": [\n{}\n  ]\n}}\n",observations.join(",\n"));
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        std::fs::write(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../proofs/quint/store/archive_rejoin.itf.json"
            ),
            trace,
        )
        .unwrap();
    } else {
        assert_eq!(
            trace,
            include_str!("../../../../../proofs/quint/store/archive_rejoin.itf.json")
        );
    }
    drop(dst);
    std::fs::remove_dir_all(path).unwrap();
}
