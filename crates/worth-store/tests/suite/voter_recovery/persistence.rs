use super::*;
use worth_store::{crc32c, Durability, FaultEffect, FaultPlan, Media, MediaOp, Store};

fn fault(disk: &RamDisk, key: MemberKey, op: MediaOp, n: u64, effect: FaultEffect) -> ClusterStore {
    // Skip the boot reservation of the local staging lease namespace.
    let n = n + u64::from(op == MediaOp::AtomicReplace);
    ClusterStore::open(
        RamMedia::with_faults(disk, FaultPlan::crash_at(op, n, effect)),
        settings(),
        member(key),
    )
    .unwrap()
}

#[test]
fn durable_vote_survives_crash_before_reply_and_no_other_candidate_can_collect_it() {
    let disk = RamDisk::new();
    drop(create(&disk, B));
    let mut b = fault(&disk, B, MediaOp::AtomicReplace, 2, FaultEffect::CrashAfter);
    let req = node(A).campaign().unwrap();
    assert!(matches!(b.vote(A, req), Err(Error::Crashed)));
    assert!(b.status().is_err());
    drop(b);
    let mut b = reopen(&disk, B);
    assert_eq!(b.status().unwrap().voted_for, Some(A));
    assert!(!b.vote(C, node(C).campaign().unwrap()).unwrap().granted());
    assert!(b.vote(A, req).unwrap().granted());
}

#[test]
fn interruption_of_trim_or_replacement_never_promotes_a_private_suffix() {
    use FaultEffect::{CrashAfter, CrashBefore, TornWrite};
    use MediaOp::{Append, AtomicReplace, Remove, Truncate};
    for (op, n, effect, large) in [
        (AtomicReplace, 2, CrashBefore, false),
        (AtomicReplace, 2, CrashAfter, false),
        (Truncate, 1, CrashBefore, false),
        (Truncate, 1, CrashAfter, false),
        (Remove, 1, CrashAfter, true),
        (AtomicReplace, 3, CrashBefore, true),
        (AtomicReplace, 3, CrashAfter, false),
        (Append, 1, TornWrite { keep: 18 }, false),
    ] {
        let disk = RamDisk::new();
        let (mut a, mut b, mut c) = (create(&disk, A), node(B), node(C));
        let old = elect(&mut a, &mut b);
        let first = a.barrier(&old, 7, b"retained", &[]).unwrap();
        agree(&mut a, &mut b, &old);
        let abandoned = a
            .publish(&old, 7, &vec![3; if large { 5000 } else { 10 }], &[])
            .unwrap();
        let new = elect(&mut b, &mut c);
        let next = b.barrier(&new, 8, b"replacement", &[]).unwrap();
        let packet = b.replicate(&new, 1).unwrap();
        disk.crash();
        drop(a);
        let mut a = fault(&disk, A, op, n, effect);
        assert_eq!(a.status().unwrap().last_durable, abandoned);
        assert!(
            matches!(a.append(B, &packet), Err(Error::Crashed)),
            "{op:?} {n} {effect:?}"
        );
        drop(a);
        let mut a = reopen(&disk, A);
        assert_eq!(a.status().unwrap().committed, first);
        assert_eq!(a.committed_record(1).unwrap(), b"retained");
        assert!(a.committed_record(2).is_err());
        let ack = a.append(B, &packet).unwrap();
        assert_eq!(ack.point(), next);
        b.commit(&new, A, ack).unwrap();
        a.append(B, &b.heartbeat(&new, 2).unwrap()).unwrap();
        assert_eq!(a.committed_record(2).unwrap(), b"replacement");
        assert_ne!(next.term, abandoned.term);
    }
}

#[test]
fn snapshot_turnover_preserves_local_vote_term_hold_and_object() {
    for effect in [FaultEffect::CrashBefore, FaultEffect::CrashAfter] {
        let disk = RamDisk::new();
        let (mut a, mut b) = (node(A), create(&disk, B));
        let t = elect(&mut a, &mut b);
        let point = a.barrier(&t, 42, b"first", &[]).unwrap();
        agree(&mut a, &mut b, &t);
        let snapshot = a.snapshot(point, b"image").unwrap();
        assert!(b.install(A, snapshot).is_err());
        b.stage(b"image").unwrap();
        b.enroll_archive(65536).unwrap();
        assert!(matches!(b.install(A, snapshot), Err(Error::ArchiveBehind)));
        b.campaign().unwrap();
        drop(b);
        let mut b = fault(&disk, B, MediaOp::AtomicReplace, 2, effect);
        b.acknowledge_archive(&custody::evidence(point)).unwrap();
        assert!(matches!(b.install(A, snapshot), Err(Error::Crashed)));
        drop(b);
        let mut b = reopen(&disk, B);
        let s = b.status().unwrap();
        assert_eq!(s.local_member, B);
        assert_eq!((s.term, s.voted_for), (2, Some(B)));
        assert_eq!(s.committed, point);
        assert_eq!(s.archived, Some(point));
        assert_eq!(s.authority_floor, 42);
        assert_eq!(
            s.snapshot_boundary == point,
            effect == FaultEffect::CrashAfter
        );
        assert!(matches!(b.install(A, snapshot), Err(Error::ArchiveBehind)));
        b.acknowledge_archive(&custody::evidence(point)).unwrap();
        b.install(A, snapshot).unwrap();
        assert_eq!(
            b.object(b.installed().unwrap().unwrap().image()).unwrap(),
            b"image"
        );
    }
}

#[test]
fn lagging_voter_installs_committed_image_and_matches_the_next_entry() {
    let disk = RamDisk::new();
    let (mut a, mut b, mut c) = (node(A), node(B), create(&disk, C));
    let t = elect(&mut a, &mut b);
    let first = a.barrier(&t, 4, b"barrier", &[]).unwrap();
    assert!(a.snapshot(first, b"premature").is_err());
    agree(&mut a, &mut b, &t);
    let snapshot = a.snapshot(first, b"base").unwrap();
    c.stage(b"base").unwrap();
    assert!(c.install(A, snapshot).is_err());
    c.append(A, &a.heartbeat(&t, 0).unwrap()).unwrap();
    c.install(A, snapshot).unwrap();
    disk.crash();
    drop(c);
    let mut c = reopen(&disk, C);
    assert_eq!(c.status().unwrap().voted_for, None);
    assert_eq!(c.status().unwrap().snapshot_boundary, first);
    a.publish(&t, 6, b"after", &[]).unwrap();
    agree(&mut a, &mut c, &t);
    assert_eq!(c.committed_record(2).unwrap(), b"after");
    assert_eq!(c.installed().unwrap().unwrap().authority_floor(), 4);
}

fn replace(disk: &RamDisk, mut bytes: Vec<u8>) {
    bytes.truncate(bytes.len() - 4);
    bytes.extend(crc32c(&bytes).to_le_bytes());
    RamMedia::new(disk)
        .atomic_replace("manifest", &bytes)
        .unwrap();
}

#[test]
fn role_and_identity_are_checked_before_repair_with_no_implicit_upgrade() {
    let disk = RamDisk::new();
    drop(Store::open(RamMedia::new(&disk), settings()).unwrap());
    let mut original = disk.contents("manifest").unwrap();
    original[..8].copy_from_slice(b"WRSTMAN2");
    original.remove(80);
    replace(&disk, original);
    let old = disk.contents("manifest").unwrap();
    assert!(matches!(
        Store::open(RamMedia::new(&disk), settings()),
        Err(Error::Corrupt {
            reason: "unsupported manifest format",
            ..
        })
    ));
    assert!(ClusterStore::provision(RamMedia::new(&disk), settings(), member(A)).is_err());
    assert!(matches!(
        ClusterStore::open(RamMedia::new(&disk), settings(), member(A)),
        Err(Error::Corrupt {
            reason: "unsupported manifest format",
            ..
        })
    ));
    assert_eq!(disk.contents("manifest").unwrap(), old);
    let disk = RamDisk::new();
    drop(create(&disk, B));
    let mut bytes = disk.contents("manifest").unwrap();
    assert!(Store::open(RamMedia::new(&disk), settings()).is_err());
    assert!(ClusterStore::open(RamMedia::new(&disk), settings(), member(C)).is_err());
    assert_eq!(disk.contents("manifest").unwrap(), bytes);
    bytes[80] = 9;
    replace(&disk, bytes);
    assert!(Store::open(RamMedia::new(&disk), settings()).is_err());
    assert!(ClusterStore::open(RamMedia::new(&disk), settings(), member(B)).is_err());
}

#[test]
fn valid_mixed_frames_are_not_repaired_as_a_torn_tail() {
    const WAL: &str = "wal/0000000000000001.wal";
    let (single, cluster) = (RamDisk::new(), RamDisk::new());
    let (s, _) = Store::open(RamMedia::new(&single), settings()).unwrap();
    let _ = s.commit(b"one", Durability::StrictFullSync, ()).unwrap();
    drop(s);
    let mut a = create(&cluster, A);
    let t = elect(&mut a, &mut node(B));
    a.barrier(&t, 0, b"one", &[]).unwrap();
    drop(a);
    let left = single.contents(WAL).unwrap();
    let right = cluster.contents(WAL).unwrap();
    RamMedia::new(&single).atomic_replace(WAL, &right).unwrap();
    RamMedia::new(&cluster).atomic_replace(WAL, &left).unwrap();
    assert!(Store::open(RamMedia::new(&single), settings()).is_err());
    assert!(ClusterStore::open(RamMedia::new(&cluster), settings(), member(A)).is_err());
    assert_eq!(single.contents(WAL).unwrap(), right);
    assert_eq!(cluster.contents(WAL).unwrap(), left);
}

#[test]
fn archive_pressure_refuses_before_assignment_and_compaction_releases_capacity() {
    let (mut a, mut b) = (node(A), node(B));
    let t = elect(&mut a, &mut b);
    a.enroll_archive(4600).unwrap();
    let point = a.barrier(&t, 1, &[9; 350], &[]).unwrap();
    agree(&mut a, &mut b, &t);
    assert!(matches!(
        a.publish(&t, 2, b"blocked", &[]),
        Err(Error::ArchivePressure)
    ));
    assert_eq!(a.status().unwrap().last_durable, point);
    a.acknowledge_archive(&custody::evidence(point)).unwrap();
    let image = a.snapshot(point, b"base").unwrap();
    a.install(A, image).unwrap();
    a.publish(&t, 2, b"admitted", &[]).unwrap();
    agree(&mut a, &mut b, &t);
    assert_eq!(b.committed_record(2).unwrap(), b"admitted");
}

#[test]
fn a_truncated_committed_log_fails_closed_without_manifest_repair() {
    let disk = RamDisk::new();
    let (mut a, mut b) = (create(&disk, A), node(B));
    let t = elect(&mut a, &mut b);
    a.barrier(&t, 1, b"required", &[]).unwrap();
    agree(&mut a, &mut b, &t);
    drop(a);
    let prior = disk.contents("manifest");
    RamMedia::new(&disk)
        .truncate("wal/0000000000000001.wal", 40)
        .unwrap();
    assert!(matches!(
        ClusterStore::open(RamMedia::new(&disk), settings(), member(A)),
        Err(Error::Corrupt { .. })
    ));
    assert_eq!(prior, disk.contents("manifest"));
}

#[test]
fn a_checksumming_peer_cannot_acknowledge_a_different_digest_at_the_same_position() {
    let (mut a, mut b) = (node(A), node(B));
    let (mut twin, mut other) = (node(A), node(B));
    let good = elect(&mut a, &mut b);
    let fork = elect(&mut twin, &mut other);
    let point = a.barrier(&good, 1, b"one", &[]).unwrap();
    twin.barrier(&fork, 1, b"two", &[]).unwrap();
    let wrong = other.append(A, &twin.replicate(&fork, 0).unwrap()).unwrap();
    assert_eq!(point.lsn, wrong.point().lsn);
    assert_ne!(point.digest, wrong.point().digest);
    assert!(a.commit(&good, B, wrong).is_err());
    assert_eq!(a.status().unwrap().committed.lsn, 0);
    let rival = other.campaign().unwrap();
    assert!(!a.vote(B, rival).unwrap().granted());
}

#[test]
fn directory_exit_after_vote_flush_cannot_supply_a_rival_vote() {
    use crate::{Landing, ScriptedMedia};
    use std::sync::atomic::{AtomicU64, Ordering};
    use worth_store::FsMedia;
    const CHILD: &str = "WORTH_VOTER_EXIT";
    if let Some(dir) = std::env::var_os(CHILD) {
        let count = AtomicU64::new(0);
        let media =
            ScriptedMedia::new(FsMedia::open(dir).unwrap()).with_hook(move |op, name, at| {
                if op == MediaOp::AtomicReplace
                    && name == "manifest"
                    && at == Landing::After
                    && count.fetch_add(1, Ordering::Relaxed) == 2
                {
                    std::process::exit(43);
                }
                Ok(())
            });
        let mut b = ClusterStore::open(media, settings(), member(B)).unwrap();
        let _ = b.vote(A, node(A).campaign().unwrap());
        panic!("vote did not reach the flush");
    }
    let path = crate::scratch_dir("durable-vote");
    drop(ClusterStore::provision(FsMedia::open(&path).unwrap(), settings(), member(B)).unwrap());
    let status=std::process::Command::new(std::env::current_exe().unwrap()).args([
        "--exact","suite::voter_recovery::persistence::directory_exit_after_vote_flush_cannot_supply_a_rival_vote"
    ]).env(CHILD,&path).status().unwrap();
    assert_eq!(status.code(), Some(43));
    let mut b = ClusterStore::open(FsMedia::open(&path).unwrap(), settings(), member(B)).unwrap();
    assert_eq!(b.status().unwrap().voted_for, Some(A));
    assert!(!b.vote(C, node(C).campaign().unwrap()).unwrap().granted());
}

#[test]
fn damaged_bytes_cannot_supply_a_read_round_from_cached_coordinates() {
    let disk = RamDisk::new();
    let (mut a, mut b) = (node(A), create(&disk, B));
    let leader = elect(&mut a, &mut b);
    a.barrier(&leader, 1, b"original", &[]).unwrap();
    agree(&mut a, &mut b, &leader);
    let request = a.begin_read(&leader).unwrap();
    assert!(disk.corrupt("wal/0000000000000001.wal", 40 + 24 + 53, b"changed"));
    assert!(b.append(A, &request).is_err());
    assert!(b.status().is_err());
}

#[test]
fn frame_cap_and_audit_chain_include_the_cluster_header() {
    use worth_id::{AuditStream, CommitSeq, RecoveryEpoch, Stamp};
    let disk = RamDisk::new();
    let (mut a, mut b) = (create(&disk, A), node(B));
    let t = elect(&mut a, &mut b);
    let previous = a.status().unwrap().committed;
    assert!(matches!(
        a.barrier(&t, 1, &vec![0; 16 * 1024 * 1024 - 52], &[]),
        Err(Error::TooLarge { .. })
    ));
    assert_eq!(a.status().unwrap().last_durable, previous);
    let point = a.barrier(&t, 1, b"delta", &[]).unwrap();
    let raw = disk.contents("wal/0000000000000001.wal").unwrap();
    assert_eq!(raw[40 + 20], 2);
    let envelope = &raw[40 + 24..];
    assert_eq!(envelope[..32], member(A).config_digest());
    assert_eq!(envelope[32..40], 1u64.to_le_bytes());
    assert_eq!(&envelope[53..], b"delta");
    let g = genesis();
    let stream = AuditStream::new(g.home, g.lineage, g.release);
    let stamp = Stamp::new(RecoveryEpoch::new(1), CommitSeq::new(1));
    assert_eq!(
        point.digest,
        stream.link(previous.digest, stamp, 2, envelope)
    );
    assert_ne!(
        point.digest,
        stream.link(previous.digest, stamp, 1, envelope)
    );
}

#[test]
fn even_a_checksummed_trim_cannot_cut_below_commit_or_snapshot() {
    for compact in [false, true] {
        let disk = RamDisk::new();
        let mut a = create(&disk, A);
        let mut b = node(B);
        let genesis = a.status().unwrap().committed;
        let t = elect(&mut a, &mut b);
        let point = a.barrier(&t, 1, b"keep", &[]).unwrap();
        agree(&mut a, &mut b, &t);
        if compact {
            let snap = a.snapshot(point, b"checkpoint").unwrap();
            a.install(A, snap).unwrap();
        }
        a.publish(&t, 2, b"private", &[]).unwrap();
        drop(a);
        let media = RamMedia::new(&disk);
        let names: Vec<_> = media
            .list("wal")
            .unwrap()
            .into_iter()
            .map(|file| format!("wal/{file}"))
            .collect();
        let before: Vec<_> = names
            .iter()
            .map(|name| disk.contents(name).unwrap())
            .collect();
        assert!(!before.is_empty());
        let mut bytes = disk.contents("manifest").unwrap();
        // The final two option tags precede the CRC. Replace just the
        // absent trim with the fully matching genesis point.
        let trim = bytes.len() - 6;
        assert_eq!(&bytes[trim..trim + 2], &[0, 0]);
        let mut marker = vec![1];
        marker.extend(genesis.lsn.to_le_bytes());
        marker.extend(genesis.term.to_le_bytes());
        marker.extend(genesis.digest);
        bytes.splice(trim..=trim, marker);
        replace(&disk, bytes);
        let invalid = disk.contents("manifest").unwrap();
        assert!(matches!(
            ClusterStore::open(media, settings(), member(A)),
            Err(Error::Corrupt { .. })
        ));
        assert_eq!(disk.contents("manifest").unwrap(), invalid);
        for (name, expected) in names.iter().zip(before) {
            assert_eq!(disk.contents(name).unwrap(), expected);
        }
    }
}
