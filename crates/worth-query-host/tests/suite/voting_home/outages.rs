use super::*;

fn trace(name: &str, vars: &str, states: &[String], expected: &str) {
    let actual = format!("{{\n  \"#meta\": {{ \"format\": \"ITF\" }},\n  \"vars\": [{vars}],\n  \"states\": [\n{}\n  ]\n}}\n", states.join(",\n"));
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        std::fs::write(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../proofs/quint/store")
                .join(name),
            actual,
        )
        .unwrap();
    } else {
        assert_eq!(actual, expected);
    }
}

#[test]
fn enrolled_bootstrap_survives_every_interruption() {
    use worth_query_host::{CursorKey, Home, HomeConfig};
    use worth_store::{FaultEffect, FaultPlan, RamDisk, RamMedia};
    let mut traced = false;
    for fault in [FaultEffect::CrashBefore, FaultEffect::CrashAfter] {
        let mut stranded = vec![];
        for n in 1..=100 {
            let disk = RamDisk::new();
            let custody = RamDisk::new();
            let open = |media, mode, retain| {
                let (site, _) =
                    VoterDeployment::new([8; 32], MEMBERS, MEMBERS[0], mode, |_, _| None);
                let site = witnessed(site, 0, &custody);
                Home::<Ops>::builder(
                    media,
                    HomeConfig::new(HOME, clock(), CursorKey::new([7; 32])),
                )
                .open_voter(if retain {
                    site.retain_archive(8192)
                } else {
                    site
                })
            };
            let observe = |op: &str, accepted: bool, enrolled: bool| {
                let published = disk.contents("manifest").is_some();
                format!(
                    r#"    {{ "op": "{op}", "published": {published}, "accepted": {accepted}, "enrolled": {enrolled} }}"#
                )
            };
            let initial = observe("start", false, false);
            let armed = RamMedia::with_faults(&disk, FaultPlan::crash_at_step(n, fault));
            let finished = open(armed, DirectoryMode::CreateOnly, true).is_ok();
            disk.crash();
            let mode = if disk.contents("manifest").is_some() {
                DirectoryMode::ExistingOnly
            } else {
                DirectoryMode::CreateOnly
            };
            let mut states = vec![];
            if !finished && !traced && mode == DirectoryMode::ExistingOnly {
                states.push(initial);
                states.push(observe("interrupt", false, false));
                let wrong = open(RamMedia::new(&disk), mode, false);
                states.push(observe("mismatch", wrong.is_ok(), false));
                assert!(matches!(wrong, Err(Error::ArchiveState)));
            }
            match open(RamMedia::new(&disk), mode, true) {
                Ok(v) => {
                    let held = v.status().unwrap().store.archived.is_some();
                    assert!(held);
                    if !states.is_empty() {
                        states.push(observe("reopen", true, held));
                        trace(
                            "voter_setup.itf.json",
                            r#""op","published","accepted","enrolled""#,
                            &states,
                            include_str!("../../../../../proofs/quint/store/voter_setup.itf.json"),
                        );
                        traced = true;
                    }
                }
                Err(e) => stranded.push((n, format!("{e:?}"))),
            }
            if finished {
                break;
            }
            assert!(n < 100);
        }
        assert!(stranded.is_empty(), "{fault:?}: {stranded:?}");
    }
    assert!(traced);
}

#[test]
fn existing_voter_refuses_a_different_retention_policy() {
    use worth_query_host::{CursorKey, Home, HomeConfig};
    use worth_store::{RamDisk, RamMedia};
    for policy in [None, Some(8192)] {
        let disk = RamDisk::new();
        let custody = RamDisk::new();
        let open = |mode, cap| {
            let (site, _) = VoterDeployment::new([8; 32], MEMBERS, MEMBERS[0], mode, |_, _| None);
            let site = witnessed(site, 0, &custody);
            let site = if let Some(bytes) = cap {
                site.retain_archive(bytes)
            } else {
                site
            };
            Home::<Ops>::builder(
                RamMedia::new(&disk),
                HomeConfig::new(HOME, clock(), CursorKey::new([7; 32])),
            )
            .open_voter(site)
        };
        assert!(matches!(
            open(DirectoryMode::CreateOnly, Some(1)),
            Err(Error::ArchivePressure)
        ));
        assert!(disk.contents("manifest").is_none());
        drop(open(DirectoryMode::CreateOnly, policy).unwrap());
        let before = disk.contents("manifest");
        for changed in [None, Some(8192), Some(16384)] {
            if changed != policy {
                assert!(matches!(
                    open(DirectoryMode::ExistingOnly, changed),
                    Err(Error::ArchiveState)
                ));
                assert_eq!(before, disk.contents("manifest"));
            }
        }
        drop(open(DirectoryMode::ExistingOnly, policy).unwrap());
    }
}

#[test]
fn fresh_survivor_can_elect_with_verified_lagging_member() {
    rejoin(false)
}

#[test]
fn genesis_peer_returns_after_first_compaction() {
    rejoin(true)
}

fn rejoin(genesis: bool) {
    use worth_query_host::{BackupArchive, BackupRequest, RecoveryLimits};
    let lag = Arc::new(AtomicBool::new(genesis));
    let offline = lag.clone();
    let world = World::network(Some(1 << 20), move |i, j| {
        (i != 2 && j != 2) || !offline.load(Ordering::Acquire)
    });
    let [a, b, c] = &world.nodes;
    a.synchronize().unwrap();
    let home = a.leader().unwrap();
    let path =
        std::env::temp_dir().join(format!("worth-survivor-{genesis}-{}", std::process::id()));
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
    if !genesis {
        c.confirm_archive(&dst, tip, limits).unwrap();
        lag.store(true, Ordering::Release);
        home.governance().register_principal(b"writer").unwrap();
        a.synchronize().unwrap();
    }
    let tip = a.archive_step(&mut dst, tip, limits).unwrap();
    b.confirm_archive(&dst, tip, limits).unwrap();
    home.checkpoint().unwrap();
    a.synchronize().unwrap();
    let boundary = b.status().unwrap().store.snapshot_boundary;
    assert_eq!(boundary.lsn, if genesis { 1 } else { 2 });
    assert_eq!(c.status().unwrap().store.committed.lsn, boundary.lsn - 1);
    world.offline.store(!genesis, Ordering::Release);
    lag.store(false, Ordering::Release);
    if genesis {
        assert!(a.synchronize().is_err());
        // Same group and LSN, different first incarnation. With no local
        // entry, the incoming image must still match the archived digest.
        let clocks = [clock(), clock(), clock()];
        clocks[0].advance(Duration::from_secs(1)).unwrap();
        let fork = World::configured(Some(1 << 20), |_, _| true, clocks);
        let other_path = path.join("fork");
        std::fs::create_dir(&other_path).unwrap();
        let mut other = BackupArchive::create(&other_path).unwrap();
        let wrong = fork.nodes[0]
            .leader()
            .unwrap()
            .storage()
            .backup(
                &mut other,
                BackupRequest {
                    attempt: [3; 32],
                    deployment: [8; 32],
                    limits,
                },
            )
            .unwrap()
            .voter_tip([4; 32])
            .unwrap();
        assert_ne!(wrong.prefix_digest(), boundary.digest);
        c.confirm_archive(&other, wrong, limits).unwrap();
        assert!(a.synchronize().is_err());
        let held = c.status().unwrap().store;
        assert_eq!(held.committed.lsn, 0);
        assert_eq!(held.archived, Some(held.committed));
    }
    let old_term = c.status().unwrap().store.term;
    let mut states = Vec::new();
    let mut observe = |op: &str, accepted: bool| {
        let state = c.status().unwrap().store;
        let joined = state.snapshot_boundary == boundary;
        let advanced = state.archived == Some(boundary);
        let caught = state.committed.lsn > boundary.lsn;
        let progressed = state.committed.lsn > boundary.lsn + 1;
        states.push(format!(r#"    {{ "op": "{op}", "accepted": {accepted}, "joined": {joined}, "advanced": {advanced}, "caught": {caught}, "progressed": {progressed} }}"#));
    };
    observe("start", false);
    c.confirm_archive(&dst, tip, limits).unwrap();
    observe("verify", true);
    assert_eq!(c.status().unwrap().store.committed.lsn, boundary.lsn - 1);
    let leader = if genesis {
        a.synchronize().unwrap();
        a
    } else {
        let result = b.campaign().unwrap();
        assert_eq!(result, CampaignStatus::Ready);
        assert!(c.status().unwrap().store.term > old_term);
        observe("campaign", result == CampaignStatus::Ready);
        b
    };
    let state = c.status().unwrap().store;
    assert_eq!(state.snapshot_boundary, boundary);
    assert_eq!(state.archived, Some(boundary));
    leader
        .leader()
        .unwrap()
        .governance()
        .register_principal(b"after")
        .unwrap();
    leader.synchronize().unwrap();
    assert_eq!(
        c.status().unwrap().store.committed,
        leader.status().unwrap().store.committed
    );
    if !genesis {
        observe("survive", true);
        trace(
            "survivor.itf.json",
            r#""op","accepted","joined","advanced","caught","progressed""#,
            &states,
            include_str!("../../../../../proofs/quint/store/survivor.itf.json"),
        );
    }
    drop(dst);
    std::fs::remove_dir_all(path).unwrap();
}
