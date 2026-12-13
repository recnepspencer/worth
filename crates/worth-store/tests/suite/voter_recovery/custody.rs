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
