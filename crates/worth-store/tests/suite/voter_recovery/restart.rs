//! A failed directory flush leaves the replacement visible to the next
//! process. Only an actual power loss chooses the durable namespace.
use super::*;
use worth_store::{AppendRequest, FaultEffect, FaultPlan, LogCoord, MediaOp};

const FIRST: &str = "wal/0000000000000001.wal";

fn opening(disk: &RamDisk, key: MemberKey, plan: FaultPlan) -> Result<ClusterStore, Error> {
    ClusterStore::open(
        RamMedia::with_faults(disk, plan),
        settings(),
        disk.site(key),
    )
}

fn visible(disk: &RamDisk, key: MemberKey, replace: u64) -> ClusterStore {
    opening(
        disk,
        key,
        FaultPlan::crash_at(
            MediaOp::AtomicReplace,
            replace,
            FaultEffect::VisibleReplaceSyncFailure,
        ),
    )
    .unwrap()
}

fn interrupted(result: Result<(), Error>) {
    assert!(
        matches!(
            result,
            Err(Error::Media {
                op: MediaOp::SyncNamespace,
                ..
            })
        ),
        "{result:?}"
    );
}

struct Image {
    disk: RamDisk,
    committed: LogCoord,
    // A donor ahead of the follower can switch the entire segment namespace.
    target: LogCoord,
}

fn snapshot(lagging: bool) -> Image {
    let disk = RamDisk::new();
    let (mut a, mut b) = (node(A), create(&disk, B));
    let t = elect(&mut a, &mut b);
    let first = a.barrier(&t, 1, b"first", &[]).unwrap();
    agree(&mut a, &mut b, &t);
    let mut c = node(C);
    if lagging {
        c.append(A, &a.replicate(&t, 0).unwrap()).unwrap();
    }
    for floor in 2..=4 {
        a.publish(&t, floor, &[7; 3500], &[]).unwrap();
        agree(&mut a, if lagging { &mut c } else { &mut b }, &t);
    }
    let target = a.status().unwrap().committed;
    let snapshot = a.snapshot(target, b"image").unwrap();
    b.stage(b"image").unwrap();
    drop(b);
    let mut b = visible(&disk, B, 2);
    let before = disk.contents("manifest").unwrap();
    interrupted(b.install(A, snapshot));
    assert_ne!(disk.contents("manifest").unwrap(), before);
    assert!(b.status().is_err());
    Image {
        disk,
        committed: if lagging { first } else { target },
        target,
    }
}

struct Conflict {
    disk: RamDisk,
    kept: LogCoord,
    private: LogCoord,
    replacement: AppendRequest,
}

fn trim(keep: bool, separate: bool) -> Conflict {
    let disk = RamDisk::new();
    let (mut a, mut b, mut c) = (create(&disk, A), node(B), node(C));
    let old = elect(&mut a, &mut b);
    if keep {
        a.barrier(&old, 1, b"retained", &[]).unwrap();
        agree(&mut a, &mut b, &old);
        let data = vec![3; if separate { 5000 } else { 12 }];
        a.publish(&old, 2, &data, &[]).unwrap();
    } else {
        a.barrier(&old, 1, b"abandoned", &[]).unwrap();
    }
    let kept = a.status().unwrap().committed;
    let private = a.status().unwrap().last_durable;
    drop(a);
    let next = elect(&mut b, &mut c);
    b.barrier(&next, 3, b"replacement", &[]).unwrap();
    let replacement = b.replicate(&next, kept.lsn).unwrap();
    // Open, observe the higher term, then publish the trim intent.
    let mut a = visible(&disk, A, 3);
    interrupted(a.append(B, &replacement).map(drop));
    assert!(a.status().is_err());
    Conflict {
        disk,
        kept,
        private,
        replacement,
    }
}

// Reconstruct the same undurable rename before every fault. Include every
// read, prefix sync, manifest replacement, removal, truncation, segment
// creation and namespace flush, stopping only past the final operation.
fn every_step(test: impl Fn(FaultPlan) -> bool) {
    for effect in [FaultEffect::CrashBefore, FaultEffect::CrashAfter] {
        for n in 1.. {
            if test(FaultPlan::crash_at_step(n, effect)) {
                assert!(n > 1);
                break;
            }
        }
    }
}

fn second_crash(disk: &RamDisk, key: MemberKey, plan: FaultPlan) -> bool {
    match opening(disk, key, plan) {
        Ok(store) => {
            drop(store);
            disk.crash();
            true
        }
        Err(Error::Crashed) => false,
        Err(e) => panic!("unexpected open failure at {plan:?}: {e:?}"),
    }
}

#[test]
fn snapshot_cleanup_keeps_a_reopenable_prefix_at_every_interruption() {
    for lagging in [false, true] {
        every_step(|plan| {
            let Image {
                disk,
                committed,
                target,
            } = snapshot(lagging);
            let completed = second_crash(&disk, B, plan);
            let b = reopen(&disk, B);
            let state = b.status().unwrap();
            assert_eq!(state.voted_for, Some(A));
            assert_eq!(state.term, 1);
            if let Some(image) = b.installed().unwrap() {
                assert_eq!(image.point(), target);
                assert_eq!(b.object(image.image()).unwrap(), b"image");
                assert_eq!(state.committed, target);
                assert_eq!(state.authority_floor, 4);
            } else {
                assert!(!completed);
                assert_eq!(state.committed, committed);
                assert_eq!(b.committed_record(1).unwrap(), b"first");
                if !lagging {
                    assert_eq!(b.committed_record(4).unwrap(), [7; 3500]);
                }
            }
            assert_eq!(state.last_durable, state.committed);
            completed
        })
    }
}

#[test]
fn trim_cleanup_preserves_the_match_and_allows_retry_at_every_interruption() {
    for (keep, separate) in [(true, false), (true, true), (false, false)] {
        every_step(|plan| {
            let Conflict {
                disk,
                kept,
                private,
                replacement,
            } = trim(keep, separate);
            let completed = second_crash(&disk, A, plan);
            let mut a = reopen(&disk, A);
            let state = a.status().unwrap();
            assert_eq!(state.term, 2);
            assert_eq!(state.committed, kept);
            assert!(state.last_durable == kept || (!completed && state.last_durable == private));
            if keep {
                assert_eq!(a.committed_record(1).unwrap(), b"retained");
            }
            let ack = a.append(B, &replacement).unwrap();
            assert_ne!(ack.point(), private);
            assert_eq!(ack.point().lsn, private.lsn);
            disk.crash();
            drop(a);
            let mut a = reopen(&disk, A);
            assert_eq!(a.status().unwrap().last_durable, ack.point());
            assert_eq!(a.status().unwrap().committed, kept);
            assert_eq!(a.append(B, &replacement).unwrap().point(), ack.point());
            completed
        })
    }
}

fn failed_flush(disk: &RamDisk, key: MemberKey, n: u64) {
    let fault = FaultPlan::crash_at(
        MediaOp::AtomicReplace,
        n,
        FaultEffect::VisibleReplaceSyncFailure,
    );
    interrupted(opening(disk, key, fault).map(drop));
}

#[test]
fn a_second_failed_reservation_leaves_the_predecessor_wal_intact() {
    let image = snapshot(true);
    let conflict = trim(true, false);
    for (disk, key, expected) in [
        (image.disk, B, image.committed),
        (conflict.disk, A, conflict.private),
    ] {
        let before = disk.contents(FIRST).unwrap();
        failed_flush(&disk, key, 1);
        assert_eq!(disk.contents(FIRST).unwrap(), before);
        disk.crash();
        assert_eq!(reopen(&disk, key).status().unwrap().last_durable, expected);
    }
}

#[test]
fn either_outcome_of_a_failed_trim_clear_allows_the_replacement() {
    for rollback in [false, true] {
        let Conflict {
            disk,
            kept,
            replacement,
            ..
        } = trim(true, false);
        failed_flush(&disk, A, 2);
        if rollback {
            disk.crash();
        }
        let mut a = reopen(&disk, A);
        assert_eq!(a.status().unwrap().last_durable, kept);
        let ack = a.append(B, &replacement).unwrap();
        drop(a);
        disk.crash();
        assert_eq!(reopen(&disk, A).status().unwrap().last_durable, ack.point());
    }
}

fn observation(
    op: &str,
    kind: &str,
    reserved: bool,
    old_bytes: bool,
    crashed: bool,
    opened: bool,
) -> Vec<(&'static str, String)> {
    vec![
        ("op", format!("{op:?}")),
        ("kind", format!("{kind:?}")),
        ("reserved", reserved.to_string()),
        ("oldBytes", old_bytes.to_string()),
        ("crashed", crashed.to_string()),
        ("opened", opened.to_string()),
    ]
}

#[test]
fn voter_cleanup_observations_match_the_recovery_model() {
    use crate::suite::quint_traces::{itf, same_as_committed};
    use crate::{Landing, ScriptedMedia};
    use std::sync::{Arc, Mutex};
    let mut states = vec![observation("init", "none", false, true, false, false)];
    let image = snapshot(false);
    let conflict = trim(true, false);
    for (kind, disk, key, op, expected) in [
        ("snapshot", image.disk, B, MediaOp::Remove, image.target),
        ("trim", conflict.disk, A, MediaOp::Truncate, conflict.kept),
    ] {
        let old = disk.contents(FIRST).unwrap();
        states.push(observation("failed", kind, false, true, false, false));
        let recorded = Arc::new(Mutex::new(None));
        let seen = recorded.clone();
        let device = disk.clone();
        let fault = FaultPlan::crash_at(op, 1, FaultEffect::CrashAfter);
        let media = ScriptedMedia::new(RamMedia::with_faults(&disk, fault)).with_hook(
            move |action, name, at| {
                if action == MediaOp::AtomicReplace && name == "manifest" && at == Landing::After {
                    *seen.lock().unwrap() =
                        Some((device.contents(name).unwrap(), device.contents(FIRST)));
                }
                Ok(())
            },
        );
        assert!(matches!(
            ClusterStore::open(media, settings(), disk.site(key)),
            Err(Error::Crashed)
        ));
        let (published, wal) = recorded
            .lock()
            .unwrap()
            .take()
            .expect("reservation before cleanup");
        states.push(observation(
            "reserve",
            kind,
            true,
            wal.as_ref() == Some(&old),
            false,
            false,
        ));
        let reserved = disk.contents("manifest") == Some(published);
        let old_bytes = disk.contents(FIRST) == Some(old);
        states.push(observation(
            "cleanupCrash",
            kind,
            reserved,
            old_bytes,
            disk.crashes() == 1,
            false,
        ));
        let state = reopen(&disk, key).status().unwrap();
        let opened = state.committed == expected && state.last_durable == expected;
        states.push(observation(
            "reopen", kind, reserved, old_bytes, false, opened,
        ));
    }
    same_as_committed(
        "voter_cleanup.itf.json",
        include_str!("../../../../../proofs/quint/store/voter_cleanup.itf.json"),
        &itf("voter_recovery/restart", &states),
    );
}
