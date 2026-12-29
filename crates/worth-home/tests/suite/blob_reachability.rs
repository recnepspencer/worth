//! Retained producer and ledger blobs travel with an environment. Unattached
//! uploads on the source have no authority or storage on the destination.

use std::sync::Arc;

use worth_authz::FieldPolicy;
use worth_home::HomeConfig;
use worth_id::HomeId;
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, EffectIntent, EffectPayload, Schema, MAIN,
    SPILL_THRESHOLD_BYTES,
};
use worth_store::{RamDisk, RamMedia, ReclaimLimits};
use worth_value::{BlobRef, InlineBytes, Value};

use super::fixture::{clock, open, principal, LABEL, LENGTH, NODE, SCOPE};

/// A producer's output long enough to be stored outside its row.
fn produced() -> InlineBytes {
    InlineBytes::try_new(vec![b'p'; SPILL_THRESHOLD_BYTES]).unwrap()
}

#[test]
fn producer_and_ledger_references_survive_collection_and_an_independent_environment_copy() {
    let schema = Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(LABEL, NODE, &[FieldPolicy::Open]))
        .aspect(AspectDecl::fields(LENGTH, NODE, &[FieldPolicy::Open]))
        .derived(DerivedDecl::new(LENGTH, &[LABEL], |_, _| {
            Ok(DerivedOutput::Inline(vec![Value::Bytes(produced())]))
        }))
        .build()
        .unwrap();
    let parent = open(&RamDisk::new(), schema, &clock());
    let blobs = parent.blobs();
    let payload = blobs.put(b"ledger").unwrap().to_bytes();
    parent
        .act(MAIN, |tx| {
            let node = tx.create(NODE, 0, SCOPE)?;
            tx.put(node, LABEL, vec![Value::text("source")])?;
            tx.enqueue_effect(EffectIntent {
                destination: 3,
                operation: 7,
                payload: EffectPayload::Blob(BlobRef::new(payload, payload, 6)),
                max_sends: None,
            });
            Ok(())
        })
        .unwrap();
    let mut upload = parent.begin_upload(principal(1)).unwrap();
    upload.push(b"private").unwrap();
    let staged = upload.commit().unwrap();
    blobs.put(b"unreachable").unwrap();
    assert_eq!(
        parent
            .reclaim_blobs(ReclaimLimits::UNBOUNDED)
            .unwrap()
            .report
            .objects_removed,
        1
    );
    let config = HomeConfig::new(HomeId::from_bytes([8; 16]), clock());
    let (fork, _) = parent
        .environment_fork(Arc::new(RamMedia::new(&RamDisk::new())), config)
        .unwrap();
    assert!(fork.abort_upload(principal(1), staged).is_err());
    parent.abort_upload(principal(1), staged).unwrap();
    assert_eq!(
        parent
            .reclaim_blobs(ReclaimLimits::UNBOUNDED)
            .unwrap()
            .report
            .objects_removed,
        1
    );
    for home in [parent, fork] {
        assert_eq!(
            home.reclaim_blobs(ReclaimLimits::UNBOUNDED)
                .unwrap()
                .report
                .objects_removed,
            0
        );
        let store = home.blobs();
        let mut contents: Vec<_> = store
            .blob_ids()
            .into_iter()
            .map(|id| store.read_all(id).unwrap())
            .collect();
        contents.sort();
        assert_eq!(
            contents,
            [b"ledger".to_vec(), produced().as_bytes().to_vec()]
        );
    }
}

#[test]
fn cold_forks_and_deletions_share_content_without_visiting_each_blob_row() {
    use worth_home::ForkNote;
    use worth_relational::DurabilityPolicy;

    let cost = |count: u8| {
        let schema = Schema::builder()
            .table(NODE)
            .aspect(AspectDecl::fields(LABEL, NODE, &[FieldPolicy::Open]))
            .build()
            .unwrap();
        let disk = RamDisk::new();
        let home = open(&disk, schema.clone(), &clock());
        let blobs = home.blobs();
        home.act(MAIN, |tx| {
            for byte in 0..count {
                let id = blobs.put(&[byte])?.to_bytes();
                let node = tx.create(NODE, 0, SCOPE)?;
                tx.put(node, LABEL, vec![Value::blob(BlobRef::new(id, id, 1))])?;
            }
            Ok(())
        })
        .unwrap();
        let inventory = blobs.inventory().unwrap();
        assert_eq!(inventory.blobs, u64::from(count));
        home.checkpoint().unwrap();
        drop(home);
        disk.crash();
        let home = open(&disk, schema, &clock());
        let before = home.tree_loads().unwrap();
        let branch = home
            .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap();
        assert_eq!(home.blobs().inventory().unwrap(), inventory);
        home.delete_branch(branch, None, worth_home::DeleteNote::None)
            .unwrap();
        let reads = home.tree_loads().unwrap() - before;
        assert_eq!(home.blobs().inventory().unwrap(), inventory);
        assert_eq!(
            home.reclaim_blobs(ReclaimLimits::UNBOUNDED)
                .unwrap()
                .report
                .objects_removed,
            0
        );
        reads
    };
    assert_eq!(cost(1), cost(128));
}
