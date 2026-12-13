use super::*;
use worth_store::{FaultEffect, FaultPlan, Media, MediaOp};

#[test]
fn directory_exit_after_vote_flush_cannot_supply_a_rival_vote() {
    use crate::{Landing, ScriptedMedia};
    use std::sync::atomic::{AtomicU64, Ordering};
    use worth_store::FsMedia;
    const CHILD: &str = "WORTH_VOTER_EXIT";
    if let Some(dir) = std::env::var_os(CHILD) {
        let count = AtomicU64::new(0);
        let witness = FsMedia::open(std::path::Path::new(&dir).join("custody")).unwrap();
        let media =
            ScriptedMedia::new(FsMedia::open(std::path::Path::new(&dir).join("data")).unwrap())
                .with_hook(move |op, name, at| {
                    if op == MediaOp::AtomicReplace
                        && name == "manifest"
                        && at == Landing::After
                        && count.fetch_add(1, Ordering::Relaxed) == 2
                    {
                        std::process::exit(43);
                    }
                    Ok(())
                });
        let mut b = ClusterStore::open(media, witness, settings(), member(B)).unwrap();
        let _ = b.vote(A, campaign(&mut node(A), &node(C)));
        panic!("vote did not reach the flush");
    }
    let path = crate::scratch_dir("durable-vote");
    drop(
        ClusterStore::provision(
            FsMedia::open(path.join("data")).unwrap(),
            FsMedia::open(path.join("custody")).unwrap(),
            settings(),
            member(B),
        )
        .unwrap(),
    );
    let status=std::process::Command::new(std::env::current_exe().unwrap()).args([
        "--exact","suite::voter_recovery::custody::directory_exit_after_vote_flush_cannot_supply_a_rival_vote"
    ]).env(CHILD,&path).status().unwrap();
    assert_eq!(status.code(), Some(43));
    let mut b = ClusterStore::open(
        FsMedia::open(path.join("data")).unwrap(),
        FsMedia::open(path.join("custody")).unwrap(),
        settings(),
        member(B),
    )
    .unwrap();
    assert_eq!(b.status().unwrap().voted_for, Some(A));
    assert!(!b
        .vote(C, campaign(&mut node(C), &node(A)))
        .unwrap()
        .granted());
}

pub(super) fn copy_data(source: &Disks) -> Disks {
    let copy = Disks::default();
    for name in ["manifest", "wal/0000000000000001.wal"] {
        copy.media()
            .atomic_replace(name, &source.data.contents(name).unwrap())
            .unwrap();
    }
    copy
}

#[test]
fn data_copy_cannot_open_or_reenroll_and_cannot_share_the_counted_identity() {
    let original = Disks::default();
    let mut b = create(&original, B);
    let copy = copy_data(&original);
    let prior = copy.data.contents("manifest");
    assert!(ClusterStore::open(copy.media(), copy.witness(), settings(), member(B)).is_err());
    assert!(ClusterStore::provision(copy.media(), copy.witness(), settings(), member(B)).is_err());
    assert!(matches!(
        ClusterStore::open(copy.media(), original.witness(), settings(), member(B)),
        Err(Error::WriterLocked)
    ));
    let req = campaign(&mut node(A), &b);
    assert!(b.vote(A, req).unwrap().granted());
    original.crash();
    drop(b);
    assert!(ClusterStore::open(copy.media(), original.witness(), settings(), member(B)).is_err());
    assert_eq!(copy.data.contents("manifest"), prior);
    let mut b = reopen(&original, B);
    assert!(b.vote(A, req).unwrap().granted());
    assert_eq!(elect(&mut b, &mut node(C)).term(), 2);
}

#[test]
fn losing_witness_custody_blocks_each_ballot_path_including_retries() {
    for action in 0..4 {
        let disk = Disks::default();
        let (mut a, mut b) = (node(A), create(&disk, B));
        let probe = a.begin_pre_vote().unwrap();
        let support = a.pre_vote(B, b.begin_pre_vote().unwrap()).unwrap();
        let req = a.campaign(B, b.pre_vote(A, probe).unwrap()).unwrap();
        if action == 3 {
            assert!(b.vote(A, req).unwrap().granted());
        }
        let prior = disk.data.contents("manifest");
        disk.witness().remove("ballot").unwrap();
        match action {
            0 => assert!(b.pre_vote(A, probe).is_err()),
            1 => assert!(b.begin_pre_vote().is_err()),
            2 => assert!(b.campaign(A, support).is_err()),
            _ => assert!(b.vote(A, req).is_err()),
        }
        assert_eq!(disk.data.contents("manifest"), prior);
        assert!(b.status().is_err());
    }
}

#[test]
fn interrupted_witness_updates_never_release_an_unrecorded_ballot() {
    // Two witness replacements each for boot, observing term, and grant.
    for n in 3..=6 {
        for effect in [FaultEffect::CrashBefore, FaultEffect::CrashAfter] {
            let d = Disks::default();
            drop(create(&d, B));
            let plan = FaultPlan::crash_at(MediaOp::AtomicReplace, n, effect);
            let mut b = ClusterStore::open(
                d.media(),
                RamMedia::with_faults(&d.custody, plan),
                settings(),
                member(B),
            )
            .unwrap();
            let req = campaign(&mut node(A), &b);
            assert!(matches!(b.vote(A, req), Err(Error::Crashed)));
            assert!(b.status().is_err());
            drop(b);
            let mut b = reopen(&d, B);
            assert_eq!(b.status().unwrap().voted_for, (n == 6).then_some(A));
            assert!(b.vote(A, req).unwrap().granted());
            assert!(!b
                .vote(C, campaign(&mut node(C), &node(A)))
                .unwrap()
                .granted());
        }
    }
}

#[test]
fn replacing_a_private_suffix_at_the_same_length_invalidates_the_old_disk() {
    let disk = Disks::default();
    let (mut a, mut b, mut c) = (create(&disk, A), node(B), node(C));
    let old = elect(&mut a, &mut b);
    a.barrier(&old, 1, b"base", &[]).unwrap();
    agree(&mut a, &mut b, &old);
    let x = a.publish(&old, 2, b"x2", &[]).unwrap();
    b.step_down();
    let new = elect(&mut b, &mut c);
    a.append(B, &b.heartbeat(&new, 1).unwrap()).unwrap();
    let before = a.status().unwrap();
    assert_eq!((before.term, before.last_durable), (2, x));
    let old_disk = copy_data(&disk);
    let y = b.barrier(&new, 2, b"y2", &[]).unwrap();
    let ack = a.append(B, &b.replicate(&new, 1).unwrap()).unwrap();
    assert_eq!(b.commit(&new, A, ack).unwrap().point(), y);
    assert_eq!(x.lsn, y.lsn);
    assert_ne!(x.digest, y.digest);
    let after = a.status().unwrap();
    assert_eq!(
        (after.term, after.voted_for, after.committed),
        (before.term, before.voted_for, before.committed)
    );
    drop(a);
    drop(b);
    let restored = ClusterStore::open(old_disk.media(), disk.witness(), settings(), member(A));
    assert!(
        matches!(restored, Err(Error::InvalidConfig { .. })),
        "old private suffix regained voting custody"
    );
    // Even the current manifest paired with the old WAL must fail before repair.
    let current = disk.data.contents("manifest").unwrap();
    old_disk
        .media()
        .atomic_replace("manifest", &current)
        .unwrap();
    assert!(matches!(
        ClusterStore::open(old_disk.media(), disk.witness(), settings(), member(A)),
        Err(Error::ArchiveDiverged)
    ));
    assert_eq!(old_disk.data.contents("manifest").unwrap(), current);
    let mut a = reopen(&disk, A);
    let successor = elect(&mut a, &mut c);
    assert_eq!(successor.term(), 3);
    assert_eq!(a.status().unwrap().last_durable, y);
}

#[test]
fn recovery_compares_the_prefix_digest_even_with_a_longer_valid_tail() {
    let disk = Disks::default();
    let mut a = create(&disk, A);
    let leader = elect(&mut a, &mut node(B));
    a.barrier(&leader, 1, b"real", &[]).unwrap();
    drop(a);

    let fork = Disks::default();
    let (mut other, mut peer) = (create(&fork, A), node(B));
    let token = elect(&mut other, &mut peer);
    other.barrier(&token, 1, b"fork", &[]).unwrap();
    agree(&mut other, &mut peer, &token);
    other.publish(&token, 2, b"extra", &[]).unwrap();
    drop(other);
    let name = "wal/0000000000000001.wal";
    let bytes = fork.data.contents(name).unwrap();
    disk.media().atomic_replace(name, &bytes).unwrap();
    assert!(matches!(
        ClusterStore::open(disk.media(), disk.witness(), settings(), member(A)),
        Err(Error::ArchiveDiverged)
    ));
    assert_eq!(disk.data.contents(name).unwrap(), bytes);
}
