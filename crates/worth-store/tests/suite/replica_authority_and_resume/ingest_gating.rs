//! Staging-sweep decoupling and replica blob-stream authority gating.

use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use worth_store::{
    BlobCharges, Durability, Error, MediaOp, RamDisk, RamMedia, ReplicaStore, StoreSource,
};

use super::{export_base, replica_binding};
use crate::{config, open_ram, Landing, ScriptedMedia};

#[test]
fn post_publish_staging_sweep_failure_still_delivers_committed_candidate() {
    let (primary, _) = open_ram(&RamDisk::new(), config(95));
    drop(
        primary
            .commit(b"base", Durability::StrictFullSync, ())
            .unwrap(),
    );
    let binding = replica_binding();
    let (mut cursor, base_bytes, base_pt) = export_base(&primary, binding, b"seed");
    let blob = vec![0x33u8; 80 << 10];
    let blob_id = primary.blobs().put(&blob).unwrap();
    let refs: BlobCharges = [(blob_id, blob.len() as u64)].into();

    let fail_sweep = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&fail_sweep);
    let disk = RamDisk::new();
    let media = ScriptedMedia::new(RamMedia::new(&disk)).with_hook(move |op, name, at| {
        if at == Landing::Before
            && op == MediaOp::List
            && name == "replica-staging"
            && flag.swap(false, Ordering::SeqCst)
        {
            return Err(Error::Media {
                op,
                name: name.to_owned(),
                kind: std::io::ErrorKind::Other,
                detail: "transient staging list failure".to_owned(),
            });
        }
        Ok(())
    });
    let (mut replica, _) =
        ReplicaStore::open(StoreSource::Shared(Arc::new(media)), config(95), binding).unwrap();
    replica
        .install(&base_bytes, [1; 32], |_| Ok::<_, Error>(()))
        .unwrap();
    cursor.resume(base_pt).unwrap();
    drop(
        primary
            .commit(b"c1", Durability::StrictFullSync, ())
            .unwrap(),
    );
    let offer = primary
        .covered_range(u64::MAX)
        .unwrap()
        .replica_extension_part(&mut cursor, |_| Ok::<_, Error>(refs.clone()))
        .unwrap()
        .unwrap();
    assert!(!offer.completes());
    replica
        .receive(&offer.into_bytes(), [2; 32], |_| {
            Ok::<_, Error>(((), refs.clone()))
        })
        .unwrap();
    cursor
        .resume_with(&replica.resume().unwrap().unwrap())
        .unwrap();
    let delta = primary
        .covered_range(u64::MAX)
        .unwrap()
        .replica_extension_part(&mut cursor, |_| Ok::<_, Error>(refs.clone()))
        .unwrap()
        .unwrap();
    fail_sweep.store(true, Ordering::SeqCst);
    let delivered = replica
        .receive(&delta.into_bytes(), [2; 32], |_| {
            Ok::<_, Error>((42u64, refs.clone()))
        })
        .unwrap();
    assert_eq!(delivered, Some(42u64));
    assert_eq!(replica.point().unwrap().lsn(), 2);
}

#[test]
fn replica_blob_stream_ingest_rejects_unauthorized_offers_retired_and_quarantined_states() {
    let (primary, _) = open_ram(&RamDisk::new(), config(96));
    drop(
        primary
            .commit(b"base", Durability::StrictFullSync, ())
            .unwrap(),
    );
    let binding = replica_binding();
    let (_, base_bytes, _) = export_base(&primary, binding, b"seed");
    let data = vec![0xABu8; 70 << 10];
    let blob_id = primary.blobs().put(&data).unwrap();
    let refs: BlobCharges = [(blob_id, data.len() as u64)].into();
    let offer = primary.blobs().export_inventory(&refs).unwrap();
    let need = primary.blobs().plan_receive(&offer).unwrap();

    let (mut replica, _) = ReplicaStore::open(
        StoreSource::Shared(Arc::new(RamMedia::new(&RamDisk::new()))),
        config(96),
        binding,
    )
    .unwrap();
    assert!(matches!(
        replica.plan_blob_receive(&offer),
        Err(Error::ReplicaRole)
    ));
    assert!(matches!(
        replica.ingest_blob_stream(&offer, &need, &mut Cursor::new(&[][..])),
        Err(Error::ReplicaRole)
    ));

    replica
        .install(&base_bytes, [1; 32], |_| Ok::<_, Error>(()))
        .unwrap();
    // Active replica with no admitted EXTENSION_OFFER must reject BOTH plan and ingest.
    assert!(matches!(
        replica.plan_blob_receive(&offer),
        Err(Error::ReplicaRole)
    ));
    assert!(matches!(
        replica.ingest_blob_stream(&offer, &need, &mut Cursor::new(&[][..])),
        Err(Error::ReplicaRole)
    ));

    // Verify retired replica refuses both plan and ingest.
    replica.retired().unwrap();
    assert!(matches!(
        replica.plan_blob_receive(&offer),
        Err(Error::ReplicaRole)
    ));
    assert!(matches!(
        replica.ingest_blob_stream(&offer, &need, &mut Cursor::new(&[][..])),
        Err(Error::ReplicaRole)
    ));

    // Verify quarantined replica refuses both plan and ingest.
    let (primary2, _) = open_ram(&RamDisk::new(), config(96));
    drop(
        primary2
            .commit(b"different-base", Durability::StrictFullSync, ())
            .unwrap(),
    );
    let (_, diverging_base, _) = export_base(&primary2, binding, b"diverging");
    let (mut q_replica, _) = ReplicaStore::open(
        StoreSource::Shared(Arc::new(RamMedia::new(&RamDisk::new()))),
        config(96),
        binding,
    )
    .unwrap();
    q_replica
        .install(&base_bytes, [1; 32], |_| Ok::<_, Error>(()))
        .unwrap();
    assert!(q_replica
        .install(&diverging_base, [2; 32], |_| Ok::<_, Error>(()))
        .is_err());
    assert!(q_replica.reseed().is_some());
    assert!(matches!(
        q_replica.plan_blob_receive(&offer),
        Err(Error::ReplicaRole)
    ));
    assert!(matches!(
        q_replica.ingest_blob_stream(&offer, &need, &mut Cursor::new(&[][..])),
        Err(Error::ReplicaRole)
    ));
}
