//! A carried block binds its scope with the frame seal stored in its 48
//! header bytes, which is the checksum its parent reference names. A carry
//! whose stored seal no longer matches the parent reference is refused, as
//! fresh admission refuses it, without a pass over the payload. Every read of
//! the scope shares the one decoded block.
use std::sync::Arc;

use worth_store_physical_format::durable_frame_seal;

use super::super::carried_manifest::CarriedManifestFrames;
use super::super::load::ResidentAdmissionContext;
use super::carried_manifest_fixture::*;
use super::support::*;
use crate::physical_runtime::ResidentAdmissionCounterCells;

/// The stored frame seal's first byte.
const STORED_SEAL_BYTE: usize = 44;

#[test]
fn a_carry_whose_seal_differs_from_its_reference_is_refused_as_fresh_admission_refuses_it() {
    let lifecycle = lifecycle();
    let counters = ResidentAdmissionCounterCells::default();
    let context = ResidentAdmissionContext::new(lifecycle.observation_state(), &counters);
    let (sealed, reference, artifact) = routing(3);
    assert_eq!(durable_frame_seal(&sealed), Some(reference.checksum()));

    let mut unverified = sealed.clone();
    unverified[STORED_SEAL_BYTE] ^= 0x20;
    assert_ne!(durable_frame_seal(&unverified), Some(reference.checksum()));
    let carried = CarriedManifestFrames::from_staged(vec![(artifact, unverified.clone())]).unwrap();
    let (admitted, cost) = crc_passes(|| {
        carried.admit_routing_block(&context, &unverified, TREE, reference, CAPACITY)
    });
    assert_eq!((admitted, cost), (None, 0));
    assert_eq!(
        fresh_routing(&lifecycle, &unverified, artifact, reference),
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
