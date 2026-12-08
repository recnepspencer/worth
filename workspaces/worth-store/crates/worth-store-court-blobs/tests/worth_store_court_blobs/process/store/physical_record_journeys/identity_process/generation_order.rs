//! A record identity leads with the generation that allocated it, so every
//! publication's records sort after every record already routed and the
//! record routing tree only grows at its right edge: each publication rewrites
//! one root-to-leaf path, across reopen, instead of rebuilding the tree.
use std::collections::BTreeSet;
use std::path::Path;

use worth_store::physical_runtime::{
    AdmittedRecordPlacementPolicy, ManifestEntryCapacity, PhysicalMutationIdempotencyMaterial,
    PhysicalRecordId, PhysicalRecordPlacementPolicy, RecordAppendBatch, RecordByteLimit,
    ServingPhysicalRuntime,
};
use worth_store_testkit_store::durable_publication::root::publish_single;
use worth_store_testkit_store::fixture::{
    serving_from_initialization_with_placement, serving_from_open,
};
use worth_store_testkit_store::physical_record_journeys::configuration;

/// The smallest branching capacity, so a hundred records already make a
/// six-level tree and a rebuild rewrites far more blocks than one path.
const CAPACITY: u16 = 2;

#[test]
fn generation_ordered_identities_append_one_routing_path_per_publication_across_reopen() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("store");
    let placement = extent_placement();
    let serving = serving_from_initialization_with_placement(&root, placement);
    let mut appended = Appended::default();
    for step in 0..96 {
        appended.publish_one(&serving, &root, placement, step);
    }
    serving.close();
    let serving = serving_from_open(&root);
    for step in 96..112 {
        appended.publish_one(&serving, &root, placement, step);
    }
    serving.close();
}

/// Every record is extent-backed, so no publication re-places earlier inline
/// records and each one routes exactly its own new record.
fn extent_placement() -> AdmittedRecordPlacementPolicy {
    let (format, _, _) = configuration();
    PhysicalRecordPlacementPolicy::builder()
        .manifest_capacity(ManifestEntryCapacity::new(CAPACITY).unwrap())
        .extent_threshold(RecordByteLimit::new(16).unwrap())
        .admit(format)
        .unwrap()
}

#[derive(Default)]
struct Appended {
    records: u64,
    last: Option<PhysicalRecordId>,
}

impl Appended {
    fn publish_one(
        &mut self,
        serving: &ServingPhysicalRuntime,
        root: &Path,
        placement: AdmittedRecordPlacementPolicy,
        step: u8,
    ) {
        let before = routing_blocks(root);
        let publication = publish_single(
            serving,
            placement,
            PhysicalMutationIdempotencyMaterial::new([step; 32]),
            RecordAppendBatch::try_from_iter([[step; 64].as_slice()]).unwrap(),
        );
        let record = publication.settled_members()[0].record_id(0).unwrap();
        self.records += 1;
        assert!(
            self.last.is_none_or(|last| last < record),
            "publication {step}: a later generation's identity sorts after every earlier one"
        );
        self.last = Some(record);
        let written = routing_blocks(root).difference(&before).count();
        assert!(
            written <= path_rewrite_bound(self.records),
            "publication {step} wrote {written} routing blocks for {} records: an append \
             rewrites one root-to-leaf path, never the whole tree",
            self.records
        );
    }
}

/// One rewritten path: each level of the packed height may split in two,
/// plus a new root. A full rebuild writes about one block per record.
fn path_rewrite_bound(records: u64) -> usize {
    let mut level = 0;
    while u64::from(CAPACITY).pow(level + 1) < records {
        level += 1;
    }
    2 * (level as usize + 1) + 1
}

/// The record routing tree's blocks, named `root-<generation>-block-<n>`.
fn routing_blocks(root: &Path) -> BTreeSet<String> {
    let mut blocks = BTreeSet::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if let Some(name) = path.file_name().and_then(|name| name.to_str())
                && name.starts_with("root-")
                && name.contains("-block-")
            {
                blocks.insert(name.to_owned());
            }
        }
    }
    blocks
}
