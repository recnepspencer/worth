//! Disk replacement, rollback, clones and unavailable transport.
use super::*;
use crate::{Landing, ScriptedMedia};
use std::io::ErrorKind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use worth_store::{Media, StoreSource, Voter};

/// Every durable file of `disk`, on a fresh device.
fn copy(disk: &RamDisk) -> RamDisk {
    fn walk(from: &RamMedia, disk: &RamDisk, to: &RamMedia, dir: &str) {
        for name in from.list(dir).unwrap_or_default() {
            let path = if dir.is_empty() {
                name.clone()
            } else {
                format!("{dir}/{name}")
            };
            if let Some(bytes) = disk.contents(&path) {
                to.atomic_replace(&path, &bytes).unwrap();
            } else {
                walk(from, disk, to, &path);
            }
        }
    }
    let out = RamDisk::new();
    walk(&RamMedia::new(disk), disk, &RamMedia::new(&out), "");
    out
}

fn committed_pair() -> (RamDisk, RamDisk, ClusterStore, ClusterStore) {
    let disk = RamDisk::new();
    let (mut a, mut b) = (node(A), create(&disk, B));
    let backup = copy(&disk);
    let t = elect(&mut a, &mut b);
    let point = a.barrier(&t, 1, b"acknowledged", &[]).unwrap();
    agree(&mut a, &mut b, &t);
    assert_eq!(a.status().unwrap().committed, point);
    (disk, backup, a, b)
}

#[test]
fn a_replaced_disk_cannot_vote_away_an_acknowledged_commit() {
    let (disk, _, a, b) = committed_pair();
    let point = a.status().unwrap().committed;
    drop((a, b));
    let blank = RamDisk::new();
    let attempted = ClusterStore::provision(RamMedia::new(&blank), settings(), disk.site(B));
    assert!(matches!(attempted, Err(Error::VoterRollback)));
    assert!(blank.contents("manifest").is_none());
    let mut c = node(C);
    let mut b = reopen(&disk, B);
    assert!(!b.vote(C, c.campaign().unwrap()).unwrap().granted());
    assert_eq!(b.status().unwrap().committed, point);
}

#[test]
fn a_replaced_disk_cannot_give_one_term_two_leaders() {
    let disk = RamDisk::new();
    let (mut a, mut b, mut c) = (node(A), create(&disk, B), node(C));
    let first = elect(&mut a, &mut b);
    drop(b);
    let rival = c.campaign().unwrap();
    assert_eq!(rival.term(), first.term());
    let blank = RamDisk::new();
    assert!(matches!(
        ClusterStore::provision(RamMedia::new(&blank), settings(), disk.site(B)),
        Err(Error::VoterRollback)
    ));
    let fresh = VoterWitness::enroll(RamMedia::new(&blank.custody), [66; 32]).unwrap();
    assert!(matches!(
        fresh.bind(ClusterConfig::new(genesis(), B).unwrap()),
        Err(Error::VoterRollback)
    ));
    assert!(!reopen(&disk, B).vote(C, rival).unwrap().granted());
}

#[test]
fn a_rolled_back_disk_cannot_vote_away_an_acknowledged_commit() {
    let (disk, backup, a, b) = committed_pair();
    drop((a, b));
    let before = backup.contents("manifest");
    assert!(matches!(
        ClusterStore::open(RamMedia::new(&backup), settings(), disk.site(B)),
        Err(Error::VoterRollback)
    ));
    assert_eq!(before, backup.contents("manifest"));
    assert_eq!(
        reopen(&disk, B).committed_record(1).unwrap(),
        b"acknowledged"
    );
}

#[test]
fn a_current_clone_cannot_run_concurrently_or_reopen_after_a_new_vote() {
    let (disk, _, a, mut b) = committed_pair();
    let clone = copy(&disk);
    assert!(matches!(
        VoterWitness::open(RamMedia::new(&disk.custody)),
        Err(Error::WriterLocked)
    ));
    b.campaign().unwrap();
    drop((a, b));
    assert!(matches!(
        ClusterStore::open(RamMedia::new(&clone), settings(), disk.site(B)),
        Err(Error::VoterRollback)
    ));
}

/// Every growing write refuses while `full`, whatever file it names.
fn filling(disk: &RamDisk, full: &Arc<AtomicBool>) -> impl Media + 'static {
    use worth_store::MediaOp;
    let full = full.clone();
    ScriptedMedia::new(RamMedia::new(disk)).with_hook(move |op, name, at| {
        if full.load(Ordering::Acquire)
            && at == Landing::Before
            && matches!(op, MediaOp::Append | MediaOp::AtomicReplace)
        {
            return Err(Error::Media {
                op,
                name: name.into(),
                kind: ErrorKind::StorageFull,
                detail: "ENOSPC".into(),
            });
        }
        Ok(())
    })
}

#[test]
fn a_full_disk_stops_the_member_without_forgetting_and_freed_space_revives_it() {
    let (disk, full) = (RamDisk::new(), Arc::new(AtomicBool::new(false)));
    let mut a = node(A);
    let mut b = ClusterStore::provision(filling(&disk, &full), settings(), disk.site(B)).unwrap();
    let t = elect(&mut a, &mut b);
    let kept = a.barrier(&t, 1, b"kept", &[]).unwrap();
    agree(&mut a, &mut b, &t);
    full.store(true, Ordering::Release);
    a.publish(&t, 2, b"no room", &[]).unwrap();
    assert!(b.append(A, &a.replicate(&t, 1).unwrap()).is_err());
    // It neither acknowledges nor votes until it is reopened.
    assert!(b.append(A, &a.heartbeat(&t, 1).unwrap()).is_err());
    assert!(b.status().is_err() || b.campaign().is_err());
    drop(b);
    // A restart needs free space too.
    let again = ClusterStore::open(filling(&disk, &full), settings(), disk.site(B));
    assert!(matches!(again, Err(Error::Media { .. })));
    full.store(false, Ordering::Release);
    let mut b = reopen(&disk, B);
    assert_eq!(b.status().unwrap().committed, kept);
    agree(&mut a, &mut b, &t);
}

/// Two voters on a link that carries small packets but not a large one,
/// as a two second budget does on a slow network. The third is down.
#[test]
fn an_entry_too_large_for_the_link_does_not_block_every_later_election() {
    const LINK: usize = 64 << 10;
    let start = |key| {
        ClusterStore::start(
            StoreSource::Shared(Arc::new(RamMedia::new(&RamDisk::new()))),
            config(7),
            member(key),
            true,
        )
        .unwrap()
    };
    let b = Arc::new(Voter::new(start(B), Arc::new(|_, _| None)).unwrap());
    let far = b.clone();
    let a = Voter::new(
        start(A),
        Arc::new(move |peer, bytes: &[u8]| {
            if peer != B || bytes.len() > LINK {
                return None;
            }
            far.receive(A, bytes, &|| false).ok()
        }),
    )
    .unwrap();
    let t = a.elect().unwrap();
    let p = a
        .propose(&t, a.status().unwrap().last_durable, 1, b"barrier", &[])
        .unwrap();
    assert!(matches!(
        a.propose(&t, p.point(), 2, &vec![7; 2 * LINK], &[]),
        Err(Error::TooLarge { .. })
    ));
    assert_eq!(a.status().unwrap().last_durable, p.point());
    let kept = a.propose(&t, p.point(), 2, b"still writable", &[]).unwrap();
    assert_eq!(kept.point().lsn, 2);
    for _ in 0..3 {
        // B is behind, so only A can win.
        let t = a.elect().unwrap();
        let last = a.status().unwrap().last_durable;
        if a.propose(&t, last, 3, b"barrier", &[]).is_ok() {
            return;
        }
    }
    panic!(
        "two healthy voters can never commit again: {:?}",
        a.status()
    );
}

#[test]
fn independent_custody_decisions_match_the_recovery_models() {
    use crate::suite::quint_traces::{itf, same_as_committed};
    let disk = RamDisk::new();
    let (mut a, mut b) = (node(A), create(&disk, B));
    let initial = copy(&disk);
    let t = elect(&mut a, &mut b);
    let voted = copy(&disk);
    let point = a.barrier(&t, 1, b"saved", &[]).unwrap();
    agree(&mut a, &mut b, &t);
    let current = copy(&disk);
    let concurrent = VoterWitness::open(RamMedia::new(&disk.custody));
    assert!(matches!(concurrent, Err(Error::WriterLocked)));
    drop((a, b));
    let blank = ClusterStore::provision(RamMedia::new(&RamDisk::new()), settings(), disk.site(B));
    let resume = |data: &RamDisk| ClusterStore::open(RamMedia::new(data), settings(), disk.site(B));
    let earlier = resume(&initial);
    let missing = resume(&voted);
    let foreign = VoterWitness::enroll(RamMedia::new(&current.custody), [81; 32])
        .unwrap()
        .bind(ClusterConfig::new(genesis(), B).unwrap());
    let recovered = resume(&current);
    let decisions = [
        concurrent.is_ok(),
        blank.is_ok(),
        earlier.is_ok(),
        missing.is_ok(),
        foreign.is_ok(),
        recovered.is_ok(),
    ];
    let status = recovered.unwrap().status().unwrap();
    assert_eq!(status.voted_for, Some(A));
    assert_eq!(status.committed, point);
    let lean = include_str!("../../../../../proofs/lean/store/ClusterQuorum.lean");
    let expected = lean
        .split_once("def resumeVector : List Nat := [")
        .unwrap()
        .1
        .split_once(']')
        .unwrap()
        .0;
    assert_eq!(
        format!("{:?}", decisions.map(u8::from)),
        format!("[{expected}]")
    );
    let observe = |op: &str, accepted: bool| {
        vec![
            ("op", format!("{op:?}")),
            ("accepted", accepted.to_string()),
        ]
    };
    let mut states = vec![
        observe("init", true),
        observe("vote", true),
        observe("match", true),
        observe("current", decisions[0]),
        observe("close", false),
    ];
    for (op, ok) in ["blank", "initial", "voted", "foreign", "current"]
        .into_iter()
        .zip(&decisions[1..])
    {
        states.push(observe(op, *ok));
    }
    same_as_committed(
        "member_continuity.itf.json",
        include_str!("../../../../../proofs/quint/store/member_continuity.itf.json"),
        &itf("voter_recovery/lost_media", &states),
    );
}

#[test]
fn an_expired_device_handle_cannot_supply_a_cached_match() {
    let disk = RamDisk::new();
    let (mut a, mut b) = (node(A), create(&disk, B));
    let t = elect(&mut a, &mut b);
    a.barrier(&t, 1, b"kept", &[]).unwrap();
    agree(&mut a, &mut b, &t);
    let request = a.begin_read(&t).unwrap();
    let clone = copy(&disk);
    disk.custody.crash();
    let mut successor =
        ClusterStore::open(RamMedia::new(&clone), settings(), disk.site(B)).unwrap();
    successor.campaign().unwrap();
    assert!(b.append(A, &request).is_err());
}

#[test]
fn custody_interruption_never_releases_an_unrecorded_vote_or_match() {
    use worth_store::{FaultEffect, FaultPlan, MediaOp};
    for effect in [
        FaultEffect::CrashBefore,
        FaultEffect::CrashAfter,
        FaultEffect::VisibleReplaceSyncFailure,
    ] {
        // Lease reservation, opening confirmation, higher term, vote, match.
        for nth in 1..=5 {
            let disk = RamDisk::new();
            drop(create(&disk, B));
            let original = copy(&disk);
            let device = RamMedia::with_faults(
                &disk.custody,
                FaultPlan::crash_at(MediaOp::AtomicReplace, nth, effect),
            );
            let grant = VoterWitness::open(device)
                .unwrap()
                .bind(ClusterConfig::new(genesis(), B).unwrap())
                .unwrap();
            let mut a = node(A);
            let attempt = || -> Result<(), Error> {
                let mut b = ClusterStore::open(RamMedia::new(&disk), settings(), grant)?;
                let request = a.campaign()?;
                let t = a.win(B, b.vote(A, request)?)?;
                a.barrier(&t, 1, b"kept", &[])?;
                b.append(A, &a.replicate(&t, 0)?)?;
                Ok(())
            };
            assert!(attempt().is_err(), "{nth} {effect:?}");
            disk.custody.crash();
            if nth == 5 {
                assert!(matches!(
                    ClusterStore::open(RamMedia::new(&original), settings(), disk.site(B)),
                    Err(Error::VoterRollback)
                ));
            }
            let mut b = reopen(&disk, B);
            if nth >= 4 {
                assert!(!b.vote(C, node(C).campaign().unwrap()).unwrap().granted());
            }
            if nth == 5 {
                assert_eq!(b.status().unwrap().last_durable.lsn, 1);
            }
        }
    }
}
