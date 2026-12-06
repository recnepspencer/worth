//! A carried block binds its scope with the whole-frame checksum derived from
//! its 48 header bytes. On the encoder's sealed bytes that is the checksum of
//! every byte, so admission is unchanged; a carry failing its own frame check
//! gets another checksum and is refused, as fresh admission refuses it, where
//! a pass over every byte admitted it. Every read of the scope shares the one
//! decoded block.
use std::sync::Arc;

use worth_store_physical_format::{
    durable_artifact_checksum, sealed_frame_artifact_checksum, ManifestBlockReference,
    PhysicalRootRoutingBlock, RootRoutingBlockDecodeLimits, DURABLE_FRAME_HEADER_BYTES,
};

use super::super::carried_manifest::CarriedManifestFrames;
use super::super::load::ResidentAdmissionContext;
use super::carried_manifest_fixture::*;
use super::support::*;
use crate::physical_runtime::ResidentAdmissionCounterCells;

/// The stored frame checksum's first byte.
const STORED_CHECKSUM_BYTE: usize = 44;

#[test]
fn a_carry_failing_its_own_frame_check_is_refused_as_fresh_admission_refuses_it() {
    let lifecycle = lifecycle();
    let counters = ResidentAdmissionCounterCells::default();
    let context = ResidentAdmissionContext::new(lifecycle.observation_state(), &counters);
    let (sealed, reference, artifact) = routing(3);
    assert_eq!(
        sealed_frame_artifact_checksum(&sealed),
        Some(reference.checksum())
    );

    // Same payload, a stored checksum that no longer verifies the frame, and
    // a parent reference naming exactly these bytes.
    let mut unverified = sealed.clone();
    unverified[STORED_CHECKSUM_BYTE] ^= 0x20;
    let every_byte = durable_artifact_checksum(&unverified);
    let unverified_ref = ManifestBlockReference::new(
        GENERATION,
        reference.block(),
        reference.level(),
        every_byte,
        reference.first(),
        reference.last(),
    )
    .unwrap();
    // The full-checksum binding the carry used held for these bytes: the
    // payload projects, and the block's reference under the checksum of every
    // byte is the parent's.
    let projected = PhysicalRootRoutingBlock::project_payload(
        &unverified[DURABLE_FRAME_HEADER_BYTES..],
        reference.block(),
        CAPACITY,
        RootRoutingBlockDecodeLimits {
            leaf_entries: u64::from(CAPACITY),
            branch_children: u64::from(CAPACITY),
        },
        unverified[9],
    )
    .unwrap();
    assert_eq!(projected.tree_identity(), TREE);
    assert_eq!(projected.reference(every_byte), unverified_ref);

    assert_ne!(
        sealed_frame_artifact_checksum(&unverified),
        Some(every_byte)
    );
    let carried = CarriedManifestFrames::from_staged(vec![(artifact, unverified.clone())]).unwrap();
    assert_eq!(
        carried.admit_routing_block(&context, &unverified, TREE, unverified_ref, CAPACITY),
        None
    );
    assert_eq!(
        fresh_routing(&lifecycle, &unverified, artifact, unverified_ref),
        None
    );
}

#[test]
fn every_read_of_a_carried_scope_shares_one_decoded_block_at_one_and_ten_times_the_reads() {
    let lifecycle = lifecycle();
    let counters = ResidentAdmissionCounterCells::default();
    let context = ResidentAdmissionContext::new(lifecycle.observation_state(), &counters);
    let (bytes, reference, artifact) = routing(3);
    let fresh = fresh_routing(&lifecycle, &bytes, artifact, reference).unwrap();
    for scale in [1, 10] {
        let carried = CarriedManifestFrames::from_staged(vec![(artifact, bytes.clone())]).unwrap();
        let (first, cost) = crc_passes(|| {
            carried
                .admit_routing_block(&context, &bytes, TREE, reference, CAPACITY)
                .unwrap()
        });
        assert_eq!((&*first, cost), (&fresh, 0));
        for _ in 0..scale {
            let (again, cost) = crc_passes(|| {
                carried
                    .admit_routing_block(&context, &bytes, TREE, reference, CAPACITY)
                    .unwrap()
            });
            assert!(
                Arc::ptr_eq(&first, &again),
                "a held block is shared, not copied"
            );
            assert_eq!(cost, 0);
        }
    }
}
