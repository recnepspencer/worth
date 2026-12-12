use super::*;
use worth_store::{BlobId, FaultEffect, FaultPlan, Media};

const IMAGE: &[u8] = b"exact donor checkpoint";
const DATA: &[u8] = b"replicated attachment";

fn damaged(payload: &[u8]) -> (RamDisk, ClusterStore, BlobId, BlobId) {
    let disk = RamDisk::new();
    let (mut a, mut b) = (node(A), create(&disk, B));
    let t = elect(&mut a, &mut b);
    let p = a.barrier(&t, 1, b"barrier", &[]).unwrap();
    agree(&mut a, &mut b, &t);
    let snapshot = a.snapshot(p, IMAGE).unwrap();
    b.stage(IMAGE).unwrap();
    b.install(A, snapshot).unwrap();
    let id = a.stage(DATA).unwrap();
    b.stage(DATA).unwrap();
    a.publish(&t, 2, b"committed", &[id]).unwrap();
    agree(&mut a, &mut b, &t);
    b.campaign().unwrap();
    drop(b);
    disk.crash();
    let media = RamMedia::new(&disk);
    for name in media.list("blobs/segments").unwrap() {
        let file = format!("blobs/segments/{name}");
        let bytes = disk.contents(&file).unwrap();
        if let Some(i) = bytes.windows(payload.len()).position(|w| w == payload) {
            assert!(disk.corrupt(&file, i, b"!"));
            assert!(ClusterStore::open(RamMedia::new(&disk), settings(), disk.site(B)).is_err());
            return (disk, a, snapshot.image(), id);
        }
    }
    panic!("fixture did not store the dependency")
}

fn intact(b: &ClusterStore, image: BlobId, id: BlobId) {
    let state = b.status().unwrap();
    assert_eq!((state.term, state.voted_for), (2, Some(B)));
    assert!(!state.leader);
    assert_eq!(state.committed.lsn, 2);
    assert_eq!(state.snapshot_boundary.lsn, 1);
    assert_eq!(b.object(image).unwrap(), IMAGE);
    assert_eq!(b.object(id).unwrap(), DATA);
    assert_eq!(b.committed_entry(2).unwrap().attachments, [id]);
}

#[test]
fn donor_repair_preserves_local_history_vote_and_term_across_every_interruption() {
    for payload in [IMAGE, DATA] {
        for effect in [FaultEffect::CrashBefore, FaultEffect::CrashAfter] {
            for n in 1.. {
                let (disk, donor, image, id) = damaged(payload);
                let plan = FaultPlan::crash_at_step(n, effect);
                let result = ClusterStore::repair_from(
                    RamMedia::with_faults(&disk, plan),
                    settings(),
                    disk.site(B),
                    &donor,
                );
                let completed = match result {
                    Ok(b) => {
                        // No additional media reads on the armed handle.
                        // A fault past the repair belongs to the caller.
                        drop(b);
                        disk.crash();
                        true
                    }
                    Err(Error::Crashed) => false,
                    Err(e) => panic!("{plan:?} {e:?}"),
                };
                let b = ClusterStore::repair_from(
                    RamMedia::new(&disk),
                    settings(),
                    disk.site(B),
                    &donor,
                )
                .unwrap();
                intact(&b, image, id);
                drop(b);
                disk.crash();
                intact(&reopen(&disk, B), image, id);
                if completed {
                    break;
                }
            }
        }
    }
}

#[test]
fn donor_cannot_recreate_identity_or_substitute_bytes() {
    let (disk, a, _, _) = damaged(IMAGE);
    assert!(ClusterStore::repair_from(
        RamMedia::new(&RamDisk::new()),
        settings(),
        disk.site(B),
        &a
    )
    .is_err());
    let mut wrong = node(C);
    wrong.stage(b"different").unwrap();
    assert!(
        ClusterStore::repair_from(RamMedia::new(&disk), settings(), disk.site(B), &wrong).is_err()
    );
    assert!(ClusterStore::repair_from(RamMedia::new(&disk), settings(), member(A), &a).is_err());
    let b = ClusterStore::repair_from(RamMedia::new(&disk), settings(), disk.site(B), &a).unwrap();
    assert_eq!(b.status().unwrap().voted_for, Some(B));
}
