use super::*;
use std::sync::Arc;
use worth_store::{
    BackupArchive, BackupCut, BackupRequest, DirectoryMode, LogCoord, Media, RecoveryLimits,
    VerifiedChain,
};

pub(super) fn evidence(point: LogCoord) -> VerifiedChain {
    let g = genesis();
    let mut dst = BackupArchive::on_media(
        Arc::new(RamMedia::new(&RamDisk::new())),
        DirectoryMode::CreateOnly,
    )
    .unwrap();
    let limits = RecoveryLimits::default();
    let mut parts = dst
        .begin(BackupRequest {
            attempt: [3; 32],
            deployment: g.cluster_id,
            limits,
        })
        .unwrap();
    let top = parts.page(b"root", &[]).unwrap();
    let cut = BackupCut {
        home: g.home,
        lineage: g.lineage,
        release: g.release,
        declarations: [1; 32],
        generation: point.lsn,
        through: point.lsn,
        epoch: point.term.try_into().unwrap(),
        incarnation: 1,
        authority_floor: 0,
        main: worth_id::CommitId::from_bytes([4; 32]),
    };
    let receipt = parts.finish_voter(cut, top, point).unwrap();
    dst.verify_chain(receipt.voter_tip([7; 32]).unwrap(), limits)
        .unwrap()
}

#[test]
fn only_a_verified_matching_history_can_release_a_voter_hold() {
    let (mut a, mut b) = (node(A), node(B));
    let t = elect(&mut a, &mut b);
    let p = a.barrier(&t, 1, b"barrier", &[]).unwrap();
    agree(&mut a, &mut b, &t);
    b.enroll_archive(65536).unwrap();
    let mut fork = p;
    fork.digest[0] ^= 1;
    assert!(b.acknowledge_archive(&evidence(fork)).is_err());
    assert_eq!(b.status().unwrap().archived.unwrap().lsn, 0);
    b.acknowledge_archive(&evidence(p)).unwrap();
    assert_eq!(b.status().unwrap().archived, Some(p));
}

#[test]
fn archive_budget_must_fit_an_ordinary_cluster_frame() {
    let (mut a, mut b) = (node(A), node(B));
    for cap in [1, 4096 + 40 + 24, 4096 + 40 + 24 + 53] {
        assert!(matches!(a.enroll_archive(cap), Err(Error::ArchivePressure)));
        assert_eq!(a.archive_cap(), None);
    }
    let t = elect(&mut a, &mut b);
    a.barrier(&t, 1, b"start", &[]).unwrap();
    agree(&mut a, &mut b, &t);
    a.publish(&t, 2, b"normal", &[]).unwrap();
}

#[test]
fn only_an_unpublished_initial_manifest_can_resume_provisioning() {
    let disk = RamDisk::new();
    let media = RamMedia::new(&disk);
    media.atomic_replace("manifest.0.tmp", b"torn").unwrap();
    media.atomic_replace("unrelated", b"occupied").unwrap();
    assert!(ClusterStore::provision(RamMedia::new(&disk), settings(), member(A)).is_err());
    assert!(disk.contents("manifest.0.tmp").is_some());
    media.remove("unrelated").unwrap();
    let mut a = create(&disk, A);
    a.campaign().unwrap();
    drop(a);
    media.atomic_replace("manifest.0.tmp", b"new").unwrap();
    assert!(ClusterStore::provision(RamMedia::new(&disk), settings(), member(A)).is_err());
    assert_eq!(reopen(&disk, A).status().unwrap().voted_for, Some(A));
}

#[test]
fn committed_entries_replay_their_original_terms_barriers_floors_and_attachments() {
    let (mut a, mut b, mut c) = (node(A), node(B), node(C));
    let t = elect(&mut a, &mut b);
    let p = a.barrier(&t, 4, b"start", &[]).unwrap();
    agree(&mut a, &mut b, &t);
    let id = a.stage(b"attachment").unwrap();
    b.stage(b"attachment").unwrap();
    let q = a.publish(&t, 5, b"body", &[id]).unwrap();
    agree(&mut a, &mut b, &t);
    let next = elect(&mut b, &mut c);
    let r = b.barrier(&next, 9, b"next", &[]).unwrap();
    agree(&mut b, &mut a, &next);
    c.stage(b"attachment").unwrap();
    for (i, (point, body, barrier, floor, ids)) in [
        (p, b"start".as_slice(), true, 4, vec![]),
        (q, b"body", false, 5, vec![id]),
        (r, b"next", true, 9, vec![]),
    ]
    .into_iter()
    .enumerate()
    {
        let index = i as u64;
        assert!(c.committed_entry(index + 1).is_err());
        c.append(B, &b.replicate(&next, index).unwrap()).unwrap();
        let e = c.committed_entry(index + 1).unwrap();
        assert_eq!(
            (e.point, e.barrier, e.floor, e.attachments),
            (point, barrier, floor, ids)
        );
        assert_eq!(e.payload, body);
    }
}

#[test]
fn read_index_checks_the_wal_without_streaming_the_last_attachment() {
    let disk = RamDisk::new();
    let media = RamMedia::new(&disk);
    let observer = media.observer();
    let (mut a, mut b) = (
        node(A),
        ClusterStore::provision(media, settings(), member(B)).unwrap(),
    );
    let t = elect(&mut a, &mut b);
    let data = vec![7; 16 << 20];
    let id = a.stage(&data).unwrap();
    b.stage(&data).unwrap();
    a.barrier(&t, 1, b"start", &[id]).unwrap();
    agree(&mut a, &mut b, &t);
    let before = observer.snapshot();
    for _ in 0..4 {
        let ack = b.append(A, &a.begin_read(&t).unwrap()).unwrap();
        a.read_index(&t, B, ack).unwrap();
    }
    let bytes = observer.snapshot().read_bytes - before.read_bytes;
    assert!(bytes > 0 && bytes < 4096, "read {bytes} bytes");
}

fn segment_bytes(disk: &RamDisk) -> u64 {
    let media = RamMedia::new(disk);
    media
        .list("blobs/segments")
        .unwrap()
        .iter()
        .map(|name| {
            media
                .stat(&format!("blobs/segments/{name}"))
                .unwrap()
                .unwrap()
        })
        .sum()
}

#[test]
fn snapshot_turnover_bounds_storage_and_honors_readers() {
    let disk = RamDisk::new();
    let (mut a, mut b) = (create(&disk, A), node(B));
    let t = elect(&mut a, &mut b);
    let id = a.stage(b"prior dependency").unwrap();
    b.stage(b"prior dependency").unwrap();
    let mut p = a.barrier(&t, 1, b"start", &[id]).unwrap();
    agree(&mut a, &mut b, &t);
    let mut reader = a.object_reader(id).unwrap();
    let mut old = None;
    for n in 1..=21u8 {
        let mut bytes = vec![n; 1 << 20];
        for (i, chunk) in bytes.chunks_mut(65536).enumerate() {
            chunk[0] = i as u8;
        }
        let image = a.snapshot(p, &bytes).unwrap();
        a.install(A, image).unwrap();
        if let Some(old) = old {
            assert!(a.object(old).is_err());
        }
        old = Some(image.image());
        assert_eq!(a.object(image.image()).unwrap(), bytes);
        assert!(segment_bytes(&disk) < 4 << 20);
        p = a.publish(&t, u64::from(n), b"step", &[]).unwrap();
        agree(&mut a, &mut b, &t);
    }
    use std::io::Read;
    let mut contents = Vec::new();
    reader.read_to_end(&mut contents).unwrap();
    assert_eq!(contents, b"prior dependency");
    drop(reader);
    drop(a);
    disk.crash();
    let a = reopen(&disk, A);
    assert!(a.object(id).is_err());
    assert!(segment_bytes(&disk) < 4 << 20);
    assert_eq!(a.status().unwrap().committed, p);
}

#[test]
fn every_image_reclamation_interruption_preserves_the_selected_image_and_suffix() {
    use worth_store::{FaultEffect, FaultPlan};
    for effect in [FaultEffect::CrashBefore, FaultEffect::CrashAfter] {
        for i in 1.. {
            let disk = RamDisk::new();
            let (mut a, mut b) = (create(&disk, A), node(B));
            let t = elect(&mut a, &mut b);
            let p = a.barrier(&t, 1, b"start", &[]).unwrap();
            agree(&mut a, &mut b, &t);
            let first = a.snapshot(p, &[1; 4096]).unwrap();
            a.install(A, first).unwrap();
            let id = a.stage(b"suffix").unwrap();
            a.publish(&t, 2, b"pending", &[id]).unwrap();
            drop(a);
            let fault = FaultPlan::crash_at_step(i, effect);
            let result = ClusterStore::open(
                RamMedia::with_faults(&disk, fault),
                settings(),
                disk.site(A),
            )
            .and_then(|mut a| {
                let second = a.snapshot(p, &[2; 4096])?;
                a.install(A, second)
            });
            assert!(
                matches!(result, Ok(()) | Err(Error::Crashed)),
                "{i} {effect:?} {result:?}"
            );
            if result.is_ok() {
                disk.crash();
            }
            let a = reopen(&disk, A);
            let image = a.installed().unwrap().unwrap();
            assert_eq!(image.point(), p);
            assert_eq!(a.object(id).unwrap(), b"suffix");
            assert_eq!(a.status().unwrap().last_durable.lsn, 2);
            let new = image.image() != first.image();
            assert_eq!(
                a.object(image.image()).unwrap(),
                [if new { 2 } else { 1 }; 4096]
            );
            if new {
                assert!(a.object(first.image()).is_err());
            }
            if result.is_ok() {
                assert!(new);
                break;
            }
        }
    }
}

#[test]
fn directory_provision_can_replace_an_abandoned_manifest_stage() {
    let path = crate::scratch_dir("voter-provision");
    let dir = worth_store::FsMedia::open(&path).unwrap();
    std::fs::write(path.join("manifest.0.tmp"), b"partial").unwrap();
    let voter = ClusterStore::provision(dir, settings(), member(A)).unwrap();
    assert_eq!(voter.status().unwrap().voted_for, None);
    assert!(!path.join("manifest.0.tmp").exists());
    drop(voter);
    assert!(ClusterStore::provision(
        worth_store::FsMedia::open(&path).unwrap(),
        settings(),
        member(A)
    )
    .is_err());
}
