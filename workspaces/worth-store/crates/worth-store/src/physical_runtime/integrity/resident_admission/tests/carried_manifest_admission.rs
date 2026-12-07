//! A routing, segment-membership or free-space membership block carried from the frame a commit staged
//! admits exactly what fresh resident admission of the same bytes admits,
//! for no CRC32C pass instead of two and one decode however often the
//! commit reads it, and refuses every other frame, scope and incarnation.
use worth_store_physical_format::integrity::{PhysicalArtifactScope, PhysicalByteRange};
use worth_store_physical_format::{
    durable_frame_seal, ManifestBlockReference, PhysicalTreeIdentity, RecordArtifactFile,
    RecordFrameCoordinate,
};

use super::super::carried_manifest::{CarriedManifestFrames, MAX_CARRIED_MANIFEST_BYTES};
use super::super::free_space::admit_resident_free_space_membership_block;
use super::super::load::ResidentAdmissionContext;
use super::carried_manifest_fixture::*;
use super::support::*;
use crate::physical_runtime::lifecycle::LifecycleCoordinator;
use crate::physical_runtime::ResidentAdmissionCounterCells;

#[test]
fn carried_blocks_equal_fresh_admission_for_no_checksum_pass_and_one_decode() {
    let lifecycle = lifecycle();
    let counters = ResidentAdmissionCounterCells::default();
    let context = ResidentAdmissionContext::new(lifecycle.observation_state(), &counters);
    let (route_bytes, route_ref, route_artifact) = routing(3);
    let (member_bytes, member_ref, member_artifact) = membership(4);
    let carried = CarriedManifestFrames::from_staged(vec![
        (route_artifact, route_bytes.clone()),
        (member_artifact, member_bytes.clone()),
    ])
    .unwrap();

    let (fresh_route, fresh_route_cost) =
        crc_passes(|| fresh_routing(&lifecycle, &route_bytes, route_artifact, route_ref));
    let (fresh_member, fresh_member_cost) =
        crc_passes(|| fresh_membership(&lifecycle, &member_bytes, member_artifact, member_ref));
    let (route, route_cost) = crc_passes(|| {
        carried.admit_routing_block(&context, &route_bytes, TREE, route_ref, CAPACITY)
    });
    let (member, member_cost) = crc_passes(|| {
        carried.admit_membership_block(&context, &member_bytes, TREE, member_ref, CAPACITY)
    });
    assert_eq!(route.as_deref(), Some(&fresh_route.unwrap()));
    assert_eq!(member, Some(fresh_member.unwrap()));
    assert_eq!((fresh_route_cost, fresh_member_cost), (2, 2));
    assert_eq!((route_cost, member_cost), (0, 0));

    // Later reads in the commit reuse the decoded block; a narrower declared
    // capacity is a different scope and is projected and bound again.
    for _ in 0..10 {
        let (again, cost) = crc_passes(|| {
            carried.admit_routing_block(&context, &route_bytes, TREE, route_ref, CAPACITY)
        });
        assert_eq!((again, cost), (route.clone(), 0));
    }
    let (wider, cost) = crc_passes(|| {
        carried.admit_routing_block(&context, &route_bytes, TREE, route_ref, CAPACITY * 2)
    });
    assert_eq!((wider, cost), (route.clone(), 0));
    assert_eq!(
        carried.admit_routing_block(&context, &route_bytes, TREE, route_ref, 2),
        None,
        "a capacity the block exceeds is refused as fresh projection refuses it"
    );
}

#[test]
fn changed_bytes_another_scope_and_a_dead_incarnation_are_refused() {
    let lifecycle = lifecycle();
    let counters = ResidentAdmissionCounterCells::default();
    let context = ResidentAdmissionContext::new(lifecycle.observation_state(), &counters);
    let (bytes, reference, artifact) = routing(3);
    let carried = CarriedManifestFrames::from_staged(vec![(artifact, bytes.clone())]).unwrap();
    let admit = |context: &ResidentAdmissionContext<'_>, resident: &[u8], tree, reference| {
        carried.admit_routing_block(context, resident, tree, reference, CAPACITY)
    };
    // Held first, so every refusal below also proves the held block is
    // returned only for its own scope.
    assert!(admit(&context, &bytes, TREE, reference).is_some());

    let mut flipped = bytes.clone();
    *flipped.last_mut().unwrap() ^= 1;
    assert_eq!(admit(&context, &flipped, TREE, reference), None);
    assert_eq!(
        fresh_routing(&lifecycle, &flipped, artifact, reference),
        None
    );
    assert_eq!(
        admit(&context, &bytes[..bytes.len() - 1], TREE, reference),
        None
    );
    assert_eq!(admit(&context, &bytes, TREE + 1, reference), None);

    let with = |checksum: u32, last: u64, block: u64| {
        ManifestBlockReference::new(
            GENERATION,
            block,
            reference.level(),
            checksum,
            reference.first(),
            id(last),
        )
        .unwrap()
    };
    let last = reference.last().ordinal();
    let checksum = reference.checksum();
    assert_eq!(
        admit(&context, &bytes, TREE, with(checksum ^ 1, last, 3)),
        None
    );
    assert_eq!(
        admit(&context, &bytes, TREE, with(checksum, last + 1, 3)),
        None
    );
    assert_eq!(admit(&context, &bytes, TREE, with(checksum, last, 4)), None);

    let admitted_only = LifecycleCoordinator::admitted();
    let dead = ResidentAdmissionContext::new(admitted_only.observation_state(), &counters);
    assert_eq!(admit(&dead, &bytes, TREE, reference), None);
    assert!(admit(&context, &bytes, TREE, reference).is_some());
}

#[test]
fn carries_hold_only_manifest_blocks_within_the_byte_bound() {
    let (bytes, _, artifact) = routing(3);
    let root = RecordArtifactFile::RootManifest {
        generation: GENERATION,
    };
    assert!(CarriedManifestFrames::from_staged(Vec::new()).is_none());
    assert!(CarriedManifestFrames::from_staged(vec![(root, bytes.clone())]).is_none());
    let oversized = vec![0; MAX_CARRIED_MANIFEST_BYTES];
    let (_, _, other) = routing(4);
    assert!(CarriedManifestFrames::from_staged(vec![
        (artifact, bytes.clone()),
        (other, oversized)
    ])
    .is_none());
    assert!(CarriedManifestFrames::from_staged(vec![
        (root, vec![0; MAX_CARRIED_MANIFEST_BYTES]),
        (artifact, bytes),
    ])
    .is_some());
}

#[test]
fn carried_cost_is_no_pass_per_block_at_one_and_ten_times_the_blocks_and_reads() {
    let lifecycle = lifecycle();
    let counters = ResidentAdmissionCounterCells::default();
    let context = ResidentAdmissionContext::new(lifecycle.observation_state(), &counters);
    for scale in [1_u64, 10] {
        let blocks = (1..=scale).map(routing).collect::<Vec<_>>();
        let carried = CarriedManifestFrames::from_staged(
            blocks
                .iter()
                .map(|(bytes, _, artifact)| (*artifact, bytes.clone()))
                .collect(),
        )
        .unwrap();
        let ((), cost) = crc_passes(|| {
            for _ in 0..scale {
                for (bytes, reference, _) in &blocks {
                    let block = carried
                        .admit_routing_block(&context, bytes, TREE, *reference, CAPACITY)
                        .unwrap();
                    assert_eq!(block.block(), reference.block());
                }
            }
        });
        assert_eq!(cost, 0, "no pass per carried block, whatever the reads");
        let ((), fresh) = crc_passes(|| {
            for (bytes, reference, artifact) in &blocks {
                assert!(fresh_routing(&lifecycle, bytes, *artifact, *reference).is_some());
            }
        });
        assert_eq!(fresh, 2 * scale, "fresh admission pays two per block");
    }
}

#[test]
fn a_carried_free_space_block_equals_fresh_admission_and_refuses_changed_bytes() {
    use worth_store_physical_format::{
        FreeSpaceMembershipBlockScopeIdentity, PhysicalFreeSpaceMembershipBlock,
        RecordFreeSpaceManifestEntry,
    };
    let lifecycle = lifecycle();
    let counters = ResidentAdmissionCounterCells::default();
    let context = ResidentAdmissionContext::new(lifecycle.observation_state(), &counters);
    let entry = RecordFreeSpaceManifestEntry::inline_frontier(1, 2, 3, 2).unwrap();
    let block =
        PhysicalFreeSpaceMembershipBlock::leaf(TREE, GENERATION, 6, vec![entry], CAPACITY).unwrap();
    let bytes = block.encode(format());
    let reference =
        block.reference(durable_frame_seal(&bytes).expect("an encoded block is a sealed frame"));
    let artifact = RecordArtifactFile::FreeSpaceMembershipBlock {
        generation: GENERATION,
        block: 6,
    };
    let fresh = |resident: &[u8]| {
        let store = store(93);
        let coordinate = RecordFrameCoordinate::new(artifact, 0, resident.len() as u32).unwrap();
        let (_pool, _allocation, lease) = loaded_frame(store, coordinate, resident);
        let scope = PhysicalArtifactScope::free_space_membership_block(
            store,
            format(),
            FreeSpaceMembershipBlockScopeIdentity::new(
                PhysicalTreeIdentity::new(TREE).unwrap(),
                reference,
            ),
            PhysicalByteRange::new(0, resident.len() as u64).unwrap(),
        );
        let context = ResidentAdmissionContext::new(lifecycle.observation_state(), &counters);
        let admitted =
            admit_resident_free_space_membership_block(&lease, scope, context.clone()).ok()?;
        admitted
            .with_owner_decoder(context, |view| view.project_block(CAPACITY))
            .ok()?
            .ok()
    };
    let carried = CarriedManifestFrames::from_staged(vec![(artifact, bytes.clone())]).unwrap();
    let (expected, fresh_cost) = crc_passes(|| fresh(&bytes));
    let (admitted, cost) =
        crc_passes(|| carried.admit_free_space_block(&context, &bytes, TREE, reference, CAPACITY));
    assert_eq!(admitted, Some(expected.unwrap()));
    assert_eq!(admitted, Some(block));
    assert_eq!((fresh_cost, cost), (2, 0));

    let mut flipped = bytes.clone();
    *flipped.last_mut().unwrap() ^= 1;
    assert_eq!(
        carried.admit_free_space_block(&context, &flipped, TREE, reference, CAPACITY),
        None
    );
    assert_eq!(fresh(&flipped), None);
    assert_eq!(
        carried.admit_free_space_block(&context, &bytes, TREE + 1, reference, CAPACITY),
        None
    );
}
