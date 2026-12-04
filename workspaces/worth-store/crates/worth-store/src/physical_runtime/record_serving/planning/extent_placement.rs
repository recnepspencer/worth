use std::collections::BTreeMap;

use worth_store_physical_format::{
    CurrentPhysicalRecordPlacement, DurableExtentManifest, DurableExtentRecordPlacement,
    ExtentArenaFrameLayout, PersistedRecordIdentity, PhysicalGeneration,
    PhysicalGenerationAuthority, RecordArtifactFile, RecordFrameCoordinate,
    DURABLE_EXTENT_FRAME_HEADER_BYTES, EXTENT_CHUNK_METADATA_BYTES,
};

use super::super::{
    arena::{ArenaReservation, ReleasedControlArenaPlacement, SharedArenaAllocationOwner},
    planning::batch_placement::ExtentInput,
    publication::extent_publication::ExtentDataPlan,
    publication::CandidateDataArtifact,
    AdmittedPhysicalRecordFormat, RecordAllocationFrontier, RecordAppendDenial, RecordAppendError,
};

pub(in crate::physical_runtime::record_serving) fn lower_extents(
    format: AdmittedPhysicalRecordFormat,
    frontier: &mut RecordAllocationFrontier,
    arena_owner: &SharedArenaAllocationOwner,
    extents: Vec<ExtentInput>,
    anchored_member_budget: bool,
    released_control_placement: Option<&ReleasedControlArenaPlacement>,
    data: &mut Vec<CandidateDataArtifact>,
    manifests: &mut Vec<(RecordFrameCoordinate, Vec<u8>)>,
    placements: &mut BTreeMap<PersistedRecordIdentity, CurrentPhysicalRecordPlacement>,
) -> Result<Vec<ArenaReservation>, RecordAppendError> {
    if released_control_placement.is_some_and(|claims| extents.len() != claims.claim_count()) {
        return Err(RecordAppendError::Denied(
            RecordAppendDenial::ReclaimFenceUnavailable,
        ));
    }
    if extents.is_empty() {
        return Ok(Vec::new());
    }
    let alignment = arena_owner
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .alignment();
    let geometry = ExtentGeometry::new(format, alignment)?;
    let layouts = extents
        .iter()
        .map(|entry| geometry.measure(entry.length))
        .collect::<Result<Vec<_>, _>>()?;
    let reservations = if released_control_placement.is_none() {
        let lengths: Vec<_> = layouts.iter().map(|(_, bytes)| *bytes).collect();
        ArenaReservation::reserve_batch(arena_owner, &lengths, anchored_member_budget).map_err(
            |cause| {
                RecordAppendError::Denied(RecordAppendDenial::ArenaAllocationUnavailable(cause))
            },
        )?
    } else {
        Vec::new()
    };
    for (index, (extent, (chunks, bytes))) in extents.into_iter().zip(layouts).enumerate() {
        let range = if let Some(claims) = released_control_placement {
            let (encoded, claim) = claims
                .claim(index)
                .expect("claim count matched extent count");
            if !claim.belongs_to(arena_owner)
                || !claim.is_live()
                || encoded != extent.length
                || claim.range().length() != bytes
            {
                return Err(RecordAppendError::Denied(
                    RecordAppendDenial::ReclaimFenceUnavailable,
                ));
            }
            claim.range()
        } else {
            reservations[index].range()
        };
        lower_extent(
            format, frontier, extent, range, &geometry, chunks, data, manifests, placements,
        )?;
    }
    Ok(reservations)
}

struct ExtentGeometry {
    layout: ExtentArenaFrameLayout,
    alignment: u64,
    maximum_frame_bytes: u32,
    chunk_payload_capacity: u32,
}

impl ExtentGeometry {
    fn new(
        format: AdmittedPhysicalRecordFormat,
        alignment: u64,
    ) -> Result<Self, RecordAppendError> {
        let oversize = RecordAppendError::Denied(RecordAppendDenial::RecordTooLarge);
        let maximum_frame_bytes = format.declaration().page_size().bytes();
        let chunk_payload_capacity = maximum_frame_bytes
            .checked_sub((DURABLE_EXTENT_FRAME_HEADER_BYTES + EXTENT_CHUNK_METADATA_BYTES) as u32)
            .ok_or_else(|| oversize.clone())?;
        let layout =
            ExtentArenaFrameLayout::new(format.declaration(), alignment).ok_or(oversize)?;
        Ok(Self {
            layout,
            alignment,
            maximum_frame_bytes,
            chunk_payload_capacity,
        })
    }

    fn measure(&self, length: u64) -> Result<(u32, u64), RecordAppendError> {
        let oversize = RecordAppendError::Denied(RecordAppendDenial::RecordTooLarge);
        let chunks = u32::try_from(length.div_ceil(u64::from(self.chunk_payload_capacity)))
            .map_err(|_| oversize.clone())?;
        Ok((chunks, self.layout.allocated_bytes(chunks).ok_or(oversize)?))
    }
}

fn lower_extent(
    format: AdmittedPhysicalRecordFormat,
    frontier: &mut RecordAllocationFrontier,
    extent: ExtentInput,
    range: worth_store_physical_format::ExtentArenaRange,
    geometry: &ExtentGeometry,
    chunk_count: u32,
    data: &mut Vec<CandidateDataArtifact>,
    manifests: &mut Vec<(RecordFrameCoordinate, Vec<u8>)>,
    placements: &mut BTreeMap<PersistedRecordIdentity, CurrentPhysicalRecordPlacement>,
) -> Result<(), RecordAppendError> {
    let extent_id = frontier.allocate_extent().ok_or(RecordAppendError::Denied(
        RecordAppendDenial::PhysicalIdentityExhausted,
    ))?;
    let extent_generation = PhysicalGenerationAuthority::for_canonical_physical_format()
        .record_extent_cell(extent_id)
        .with_extent_generation(
            PhysicalGeneration::from_raw(1).expect("initial extent generation is nonzero"),
        );
    let manifest = DurableExtentManifest::new(
        format.declaration(),
        extent.record,
        extent_generation,
        extent.length,
        geometry.maximum_frame_bytes,
        chunk_count,
        geometry.alignment,
    )
    .ok_or(RecordAppendError::Denied(
        RecordAppendDenial::RecordTooLarge,
    ))?;
    let artifact = RecordArtifactFile::ExtentArena {
        arena: range.arena().get(),
    };
    let manifest_bytes = manifest.encode(format.declaration());
    manifests.push((
        RecordFrameCoordinate::new(artifact, range.offset(), manifest_bytes.len() as u32).ok_or(
            RecordAppendError::Denied(RecordAppendDenial::RecordTooLarge),
        )?,
        manifest_bytes,
    ));
    data.push(CandidateDataArtifact::Extent(ExtentDataPlan {
        artifact,
        range,
        manifest,
        source: extent.source,
    }));
    placements.insert(
        extent.record,
        CurrentPhysicalRecordPlacement::Extent(
            DurableExtentRecordPlacement::new_selected(
                extent.record,
                extent_generation,
                extent.length,
                range,
                extent.route_metadata,
            )
            .ok_or(RecordAppendError::Denied(
                RecordAppendDenial::RecordTooLarge,
            ))?,
        ),
    );
    Ok(())
}
