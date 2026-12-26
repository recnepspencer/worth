//! Replica checkpoint authority revocation, historical seed idempotency,
//! multipart resume preservation, and authenticated `have/need` negotiation.

mod ingest_gating;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use worth_store::{
    BackupCut, BackupRequest, BlobCharges, Durability, Error, ExportCursor, RamDisk, RamMedia,
    RecoveryLimits, ReplicaBinding, ReplicaConfig, ReplicaPageWriter, ReplicaStore, Store,
    StoreSource,
};

use crate::{config, open_ram};

fn replica_binding() -> ReplicaBinding {
    ReplicaBinding {
        lineage: [11; 32],
        release: [12; 32],
        member: [13; 32],
        generation: 1,
        channel: [14; 32],
        authority: [15; 32],
    }
}

fn export_base(
    primary: &Store,
    binding: ReplicaBinding,
    tag: &[u8],
) -> (ExportCursor, Vec<u8>, worth_store::ReplicaPoint) {
    let req = BackupRequest {
        attempt: binding.channel,
        deployment: [19; 32],
        limits: RecoveryLimits::default(),
    };
    let (cursor, transfer) = ExportCursor::base_part(primary, binding, req, |dst, r| {
        let mut parts = dst.begin(r)?;
        let top = parts.page(tag, &[])?;
        parts.finish(
            &primary.covered_range(u64::MAX)?,
            BackupCut {
                home: primary.home(),
                lineage: binding.lineage,
                release: binding.release,
                declarations: [16; 32],
                generation: 1,
                through: primary.last_lsn().get(),
                epoch: primary.epoch().get(),
                incarnation: 1,
                authority_floor: 0,
                main: worth_id::CommitId::from_bytes([17; 32]),
            },
            top,
        )
    })
    .unwrap();
    let pt = transfer.point();
    (cursor, transfer.into_bytes(), pt)
}

#[test]
fn replica_checkpoint_writer_is_revoked_immediately_after_closure_returns() {
    let (primary, _) = open_ram(&RamDisk::new(), config(90));
    drop(
        primary
            .commit(b"base", Durability::StrictFullSync, ())
            .unwrap(),
    );
    let binding = replica_binding();
    let (_, base, _) = export_base(&primary, binding, b"seed");

    let disk = RamDisk::new();
    let (mut replica, _) = ReplicaStore::open(
        StoreSource::Shared(Arc::new(RamMedia::new(&disk))),
        config(90),
        binding,
    )
    .unwrap();
    replica
        .install(&base, [1; 32], |_| Ok::<_, Error>(()))
        .unwrap();

    let leaked: Mutex<Option<ReplicaPageWriter>> = Mutex::new(None);
    replica
        .checkpoint_state(|writer| {
            let root = writer.write(b"ckpt", &[])?;
            *leaked.lock().unwrap() = Some(writer);
            Ok::<_, Error>(vec![root])
        })
        .unwrap();
    let stashed = leaked.into_inner().unwrap().expect("stashed writer");
    assert!(matches!(
        stashed.write(b"illegal", &[]),
        Err(Error::ReplicaRole)
    ));
}

#[test]
fn redelivering_original_seed_after_replica_checkpoint_never_quarantines() {
    let (primary, _) = open_ram(&RamDisk::new(), config(91));
    drop(
        primary
            .commit(b"base", Durability::StrictFullSync, ())
            .unwrap(),
    );
    let binding = replica_binding();
    let (mut cursor, base_bytes, base_pt) = export_base(&primary, binding, b"seed");

    let disk = RamDisk::new();
    let (mut replica, _) = ReplicaStore::open(
        StoreSource::Shared(Arc::new(RamMedia::new(&disk))),
        config(91).with_replica(ReplicaConfig::new().checkpoint_every_records(2)),
        binding,
    )
    .unwrap();
    replica
        .install(&base_bytes, [1; 32], |_| Ok::<_, Error>(()))
        .unwrap();
    assert_eq!(replica.installed(), Some(base_pt));
    cursor.resume(base_pt).unwrap();

    for i in 0..3u32 {
        drop(
            primary
                .commit(&i.to_le_bytes(), Durability::StrictFullSync, ())
                .unwrap(),
        );
        let pkt = primary
            .covered_range(u64::MAX)
            .unwrap()
            .replica_extension_part(&mut cursor, |_| Ok::<_, Error>(Default::default()))
            .unwrap()
            .unwrap();
        let pt = pkt.point();
        replica
            .receive(&pkt.into_bytes(), [2; 32], |_| {
                Ok::<_, Error>(((), Default::default()))
            })
            .unwrap();
        cursor.resume(pt).unwrap();
    }
    replica
        .checkpoint_state(|writer| Ok::<_, Error>(vec![writer.write(b"ckpt-3", &[])?]))
        .unwrap();
    assert_ne!(replica.base(), replica.installed());

    replica
        .install(&base_bytes, [1; 32], |_| Ok::<_, Error>(()))
        .unwrap();
    assert_eq!(replica.reseed(), None);
    assert_eq!(replica.point().unwrap().lsn(), 4);
}

#[test]
fn replica_checkpoint_preserves_staged_multipart_resume_without_stranding() {
    let (primary, _) = open_ram(&RamDisk::new(), config(92));
    drop(
        primary
            .commit(b"base", Durability::StrictFullSync, ())
            .unwrap(),
    );
    let binding = replica_binding();
    let (mut cursor, base_bytes, base_pt) = export_base(&primary, binding, b"seed");

    let disk = RamDisk::new();
    let (mut replica, _) = ReplicaStore::open(
        StoreSource::Shared(Arc::new(RamMedia::new(&disk))),
        config(92),
        binding,
    )
    .unwrap();
    replica
        .install(&base_bytes, [1; 32], |_| Ok::<_, Error>(()))
        .unwrap();
    cursor.resume(base_pt).unwrap();

    let wide = vec![0x42u8; 36 << 20];
    drop(
        primary
            .commit(&wide, Durability::StrictFullSync, ())
            .unwrap(),
    );
    let part0 = primary
        .covered_range(u64::MAX)
        .unwrap()
        .replica_extension_part(&mut cursor, |_| Ok::<_, Error>(Default::default()))
        .unwrap()
        .unwrap();
    assert!(!part0.completes());
    assert_eq!(
        replica
            .receive(&part0.into_bytes(), [2; 32], |_| Ok::<_, Error>((
                (),
                Default::default()
            )))
            .unwrap(),
        None
    );
    let staged_before = replica.resume().unwrap().unwrap();
    assert_eq!(staged_before.held.unwrap().parts, 1);

    replica
        .checkpoint_state(|writer| Ok::<_, Error>(vec![writer.write(b"ckpt", &[])?]))
        .unwrap();
    assert_eq!(replica.resume().unwrap().unwrap(), staged_before);
    cursor
        .resume_with(&replica.resume().unwrap().unwrap())
        .unwrap();

    let mut completed = false;
    while let Some(pkt) = primary
        .covered_range(u64::MAX)
        .unwrap()
        .replica_extension_part(&mut cursor, |_| Ok::<_, Error>(Default::default()))
        .unwrap()
    {
        let last = pkt.completes();
        let res = replica
            .receive(&pkt.into_bytes(), [3; 32], |_| {
                Ok::<_, Error>(((), Default::default()))
            })
            .unwrap();
        if last {
            assert!(res.is_some());
            completed = true;
            break;
        }
    }
    assert!(completed);
}

#[test]
fn authenticated_replica_extension_negotiates_have_need_and_sends_zero_duplicate_chunks() {
    let (primary, _) = open_ram(&RamDisk::new(), config(93));
    drop(
        primary
            .commit(b"base", Durability::StrictFullSync, ())
            .unwrap(),
    );
    let binding = replica_binding();
    let (mut cursor, base_bytes, base_pt) = export_base(&primary, binding, b"seed");

    let replica_disk = RamDisk::new();
    let (mut replica, _) = ReplicaStore::open(
        StoreSource::Shared(Arc::new(RamMedia::new(&replica_disk))),
        config(93),
        binding,
    )
    .unwrap();
    replica
        .install(&base_bytes, [1; 32], |_| Ok::<_, Error>(()))
        .unwrap();
    cursor.resume(base_pt).unwrap();

    let big_blob: Vec<u8> = (0..(256 * 1024usize))
        .map(|i| ((i.wrapping_mul(31) ^ (i >> 7) ^ (i >> 16)) & 0xFF) as u8)
        .collect();
    let blob_id = primary.blobs().put(&big_blob).unwrap();
    let mut refs = BTreeMap::new();
    refs.insert(blob_id, big_blob.len() as u64);

    let deliver = |primary: &Store,
                   cursor: &mut ExportCursor,
                   replica: &mut ReplicaStore,
                   refs: &BlobCharges|
     -> usize {
        let mut data_bytes = 0usize;
        loop {
            let pkt = primary
                .covered_range(u64::MAX)
                .unwrap()
                .replica_extension_part(cursor, |_| Ok::<_, Error>(refs.clone()))
                .unwrap()
                .unwrap();
            let completes = pkt.completes();
            let raw = pkt.into_bytes();
            if completes {
                data_bytes += raw.len();
            }
            let applied = replica
                .receive(&raw, [2; 32], |_| Ok::<_, Error>(((), refs.clone())))
                .unwrap();
            let resume = replica.resume().unwrap().unwrap();
            cursor.resume_with(&resume).unwrap();
            if applied.is_some() {
                return data_bytes;
            }
        }
    };

    drop(
        primary
            .commit(b"c1", Durability::StrictFullSync, ())
            .unwrap(),
    );
    let first_bytes = deliver(&primary, &mut cursor, &mut replica, &refs);
    assert!(first_bytes >= big_blob.len());

    drop(
        primary
            .commit(b"c2", Durability::StrictFullSync, ())
            .unwrap(),
    );
    let second_bytes = deliver(&primary, &mut cursor, &mut replica, &refs);
    assert!(
        second_bytes < 2048,
        "duplicate blob transfer must send 0 chunk bytes via have/need, sent {second_bytes}"
    );
    let (reader, _) = replica.checkpoint();
    assert_eq!(reader.read_blob(blob_id).unwrap(), big_blob);
}
