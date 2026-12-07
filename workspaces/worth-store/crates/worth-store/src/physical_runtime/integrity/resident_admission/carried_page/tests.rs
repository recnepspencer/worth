//! A staged tail page carried from its WAL-bound frame admits exactly the
//! resident bytes it proved, projecting what an independent decode of those
//! bytes reads with no CRC32C pass, and refuses everything else.
use sha2::{Digest, Sha256};
use worth_store_physical_format::wal::{LogSequenceNumber, WalLsnRange};
use worth_store_physical_format::{
    append_unsealed_inline_records, certification_crc32c_invocations, decode_data_frame_page_lsn,
    inspect_inline_page, inspect_inline_page_records, DurableFrameKind, InlineRecordAppend,
    PageGenerationCell, PersistedRecordIdentity, PhysicalGeneration, PhysicalGenerationAuthority,
    PhysicalPageId, PhysicalRecordFormatDeclaration, PhysicalRecordSlot, PhysicalSegmentId,
    RecordArtifactFile, RecordFrameCoordinate,
};

use super::CarriedInlinePageAdmission;
use crate::physical_runtime::durability::{
    CertifiedPriorPageBasis, PhysicalDataFrameIdentity, PreparedPhysicalDataFrame,
    PreparedPhysicalDataPlan, WalBoundPhysicalDataPlan,
};
use crate::physical_runtime::integrity::ResidentAdmissionContext;
use crate::physical_runtime::lifecycle::LifecycleCoordinator;
use crate::physical_runtime::ResidentAdmissionCounterCells;

fn format() -> PhysicalRecordFormatDeclaration {
    PhysicalRecordFormatDeclaration::builder().admit().unwrap()
}

fn page(generation: u64) -> PageGenerationCell {
    PhysicalGenerationAuthority::for_canonical_physical_format()
        .page_cell(
            PhysicalSegmentId::from_raw(4).unwrap(),
            PhysicalPageId::from_raw(2).unwrap(),
        )
        .with_page_generation(PhysicalGeneration::from_raw(generation).unwrap())
}

/// Two records on a fresh page, admitted and stamped by the real data plan.
fn bound_plan() -> WalBoundPhysicalDataPlan {
    let authority = PhysicalGenerationAuthority::for_canonical_physical_format();
    let page = page(3);
    let payloads = [vec![0x5a; 700], vec![0xa5; 1_300]];
    let records = payloads
        .iter()
        .enumerate()
        .map(|(index, payload)| {
            let slot = authority
                .slot_cell(
                    page.segment_id(),
                    page.page_id(),
                    PhysicalRecordSlot::from_raw(index as u16 + 1).unwrap(),
                )
                .with_slot_generation(PhysicalGeneration::from_raw(1).unwrap());
            let record = PersistedRecordIdentity::new([9; 16], index as u64 + 1).unwrap();
            InlineRecordAppend::new(record, slot, payload)
        })
        .collect::<Vec<_>>();
    let (unsealed, _) = append_unsealed_inline_records(format(), page, None, &records).unwrap();
    let artifact = RecordArtifactFile::Segment {
        segment: 4,
        generation: 1,
    };
    let target =
        PhysicalDataFrameIdentity::inline_page(page, artifact, 0, unsealed.len() as u32).unwrap();
    let prior = CertifiedPriorPageBasis::for_unmaterialized_target(target);
    let frame =
        PreparedPhysicalDataFrame::new(target, prior, vec![0, 1], unsealed, format()).unwrap();
    let range = WalLsnRange::new(LogSequenceNumber::new(41), LogSequenceNumber::new(43)).unwrap();
    match PreparedPhysicalDataPlan::new(vec![frame], 2)
        .unwrap()
        .bind(range)
    {
        Ok(bound) => bound,
        Err(_) => panic!("the admitted page binds"),
    }
}

fn live() -> LifecycleCoordinator {
    let lifecycle = LifecycleCoordinator::admitted();
    lifecycle.progress_to_media_owned();
    lifecycle
}

fn carried(plan: &WalBoundPhysicalDataPlan) -> (CarriedInlinePageAdmission, Vec<u8>) {
    let frames = plan.frames().unwrap();
    let carried = CarriedInlinePageAdmission::from_last_inline_page(frames).unwrap();
    (carried, frames[0].bytes().to_vec())
}

fn coordinate(bytes: &[u8]) -> RecordFrameCoordinate {
    let artifact = RecordArtifactFile::Segment {
        segment: 4,
        generation: 1,
    };
    RecordFrameCoordinate::new(artifact, 0, bytes.len() as u32).unwrap()
}

#[test]
fn an_exact_resident_copy_projects_the_independent_decode_without_a_checksum_pass() {
    let plan = bound_plan();
    let (carried, stamped) = carried(&plan);
    let resident = stamped.clone();
    let lifecycle = live();
    let counters = ResidentAdmissionCounterCells::default();
    let context = ResidentAdmissionContext::new(lifecycle.observation_state(), &counters);
    let before = certification_crc32c_invocations();
    let admitted = carried
        .admit_exact(&context, &resident, page(3), coordinate(&resident))
        .expect("the staged bytes admit");
    assert_eq!(certification_crc32c_invocations(), before);

    // Independent oracle: the public format decoders over the same bytes. The
    // decode fresh validation runs pays a checksum pass the carry does not.
    let geometry = inspect_inline_page(format(), &stamped).unwrap();
    assert!(certification_crc32c_invocations() > before);
    let descriptors = inspect_inline_page_records(format(), &stamped).unwrap();
    let projection = &admitted.projection;
    assert_eq!(admitted.bytes, stamped, "the image is the resident bytes");
    assert_eq!(projection.page, geometry.page_cell());
    assert_eq!(projection.slot_count, geometry.slot_count());
    assert_eq!(projection.free_bytes, geometry.free_bytes());
    assert_eq!(projection.records.len(), descriptors.len());
    for (observed, expected) in projection.records.iter().zip(&descriptors) {
        assert_eq!(observed.record, expected.record());
        assert_eq!(observed.slot, expected.slot());
        assert_eq!(observed.slot_generation, expected.slot_generation().get());
        assert_eq!(observed.payload_bytes, expected.payload_bytes());
    }
    let basis = projection.prior_basis;
    assert_eq!(
        basis.encoded_digest(),
        <[u8; 32]>::from(Sha256::digest(&stamped))
    );
    assert_eq!(
        Ok(basis.page_lsn()),
        decode_data_frame_page_lsn(&stamped, DurableFrameKind::InlinePage)
    );
    assert_eq!(basis.page_lsn().get(), 42, "the stamp's resulting LSN");
    assert_eq!(basis.coordinate(), coordinate(&stamped));
}

#[test]
fn other_bytes_another_page_or_coordinate_and_a_dead_incarnation_are_refused() {
    let plan = bound_plan();
    let lifecycle = live();
    let counters = ResidentAdmissionCounterCells::default();
    let context = ResidentAdmissionContext::new(lifecycle.observation_state(), &counters);
    let (_, stamped) = carried(&plan);
    let at = coordinate(&stamped);

    // One flipped payload bit: the carried proof never covers changed bytes.
    let mut changed = stamped.clone();
    *changed.last_mut().unwrap() ^= 1;
    let refused = |resident: &[u8], page, coordinate| {
        carried(&plan)
            .0
            .admit_exact(&context, resident, page, coordinate)
            .is_none()
    };
    assert!(refused(&changed, page(3), at));
    assert!(refused(&stamped[..stamped.len() - 1], page(3), at));
    assert!(refused(&stamped, page(4), at));
    let moved = RecordFrameCoordinate::new(at.artifact(), at.length().into(), at.length()).unwrap();
    assert!(refused(&stamped, page(3), moved));

    // A Store that left serving admits nothing from its carry.
    let admitted_only = LifecycleCoordinator::admitted();
    let dead = ResidentAdmissionContext::new(admitted_only.observation_state(), &counters);
    assert!(carried(&plan)
        .0
        .admit_exact(&dead, &stamped, page(3), at)
        .is_none());
}
