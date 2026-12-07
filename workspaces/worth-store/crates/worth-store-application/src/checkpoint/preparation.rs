//! Capture and frame preparation under one original request scope, before effect.
use super::ApplicationHomeCheckpointDenial;
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};
use worth_store::physical_runtime::{
    AnchoredRecordMember, AnchoredRecords, ServingPhysicalRuntime,
};
use worth_store_relational::{
    CapturedHomeRelationalSection, PreparedCompleteRelationalSection, RelationalCheckpointStaging,
    RelationalSectionCheckpointDenial,
};

pub(super) struct PreparedHomeCheckpoint {
    pub(super) native: PreparedCompleteRelationalSection,
    pub(super) world: worth_runtime_world::facade::PreparedWorldCheckpoint,
    pub(super) payload: crate::frame_encoding::EncodedHomeFrame,
    pub(super) members: Vec<AnchoredRecordMember>,
    pub(super) member_memory: Option<ExecutionMemoryReservation>,
    pub(super) transport_memory: Option<ExecutionMemoryReservation>,
    pub(super) generation: u64,
    pub(super) identity: super::owner::HomeManifestPublication,
}

pub(super) struct PreparedHomeInput {
    pub(super) staging: RelationalCheckpointStaging,
    pub(super) payload: crate::frame_encoding::EncodedHomeFrame,
    pub(super) members: Vec<AnchoredRecordMember>,
    pub(super) member_memory: Option<ExecutionMemoryReservation>,
    pub(super) transport_memory: Option<ExecutionMemoryReservation>,
    pub(super) generation: u64,
    pub(super) identity: super::owner::HomeManifestPublication,
}

impl PreparedHomeCheckpoint {
    pub(super) fn into_parts(
        self,
        staging: RelationalCheckpointStaging,
    ) -> (
        PreparedCompleteRelationalSection,
        worth_runtime_world::facade::PreparedWorldCheckpoint,
        PreparedHomeInput,
    ) {
        (
            self.native,
            self.world,
            PreparedHomeInput {
                staging,
                payload: self.payload,
                members: self.members,
                member_memory: self.member_memory,
                transport_memory: self.transport_memory,
                generation: self.generation,
                identity: self.identity,
            },
        )
    }
}

pub(super) fn prepare_attempt(
    serving: &ServingPhysicalRuntime,
    owner: &super::owner::HomeCheckpointOwner,
    execution: &ExecutionRequest<'_, '_>,
    world: &worth_runtime_world::facade::WorldCheckpointPort,
    signal: &worth_signal::facade::durability::SignalAuthoredCheckpointPort,
    native: impl FnOnce(
        worth_foundational::facade::HomeIdentity,
        [u64; 3],
        [u8; 32],
        &mut RelationalCheckpointStaging,
        &AnchoredRecords<'_>,
    ) -> Result<CapturedHomeRelationalSection, RelationalSectionCheckpointDenial>,
) -> Result<
    (
        std::sync::Arc<super::owner::HomeCheckpointAttempt>,
        super::physical_publication::PublicationDriverLoan,
        PreparedHomeInput,
    ),
    ApplicationHomeCheckpointDenial,
> {
    use ApplicationHomeCheckpointDenial as Denial;
    // Keep the actual capture outside Execution's generic scope carriers. The
    // Native/World owners are large; copying their possible result through
    // each carrier consumed the default thread stack before source admission.
    let mut captured = None;
    let scope = execution.prepare_native(|_| {
        captured = Some(capture_in_scope(
            serving, owner, execution, world, signal, native,
        ));
        // Execution still sees domain refusal as refusal. Its carrier need
        // not copy the retained physical failure or prepared owner.
        match captured.as_ref().expect("capture just completed") {
            Ok(_) => Ok(()),
            Err(_) => Err(CaptureRefused),
        }
    });
    // A capture the scope then refuses still staged chunks: release them.
    if let Err(cause) = scope {
        return Err(match captured {
            Some(Ok((_, staging))) => {
                super::chunk_staging::release_from(serving, staging, Denial::Execution(cause))
            }
            _ => Denial::Execution(cause),
        });
    }
    let (prepared, staging) =
        captured.expect("completed preparation retained its original capture")?;
    let (native, world, input) = prepared.into_parts(staging);
    match owner.install(native, world, execution) {
        Ok((attempt, driver)) => Ok((attempt, driver, input)),
        Err(refusal) => Err(super::chunk_staging::release_from(
            serving,
            input.staging,
            refusal,
        )),
    }
}

struct CaptureRefused;

fn capture_in_scope(
    serving: &ServingPhysicalRuntime,
    owner: &super::owner::HomeCheckpointOwner,
    execution: &ExecutionRequest<'_, '_>,
    world: &worth_runtime_world::facade::WorldCheckpointPort,
    signal: &worth_signal::facade::durability::SignalAuthoredCheckpointPort,
    native: impl FnOnce(
        worth_foundational::facade::HomeIdentity,
        [u64; 3],
        [u8; 32],
        &mut RelationalCheckpointStaging,
        &AnchoredRecords<'_>,
    ) -> Result<CapturedHomeRelationalSection, RelationalSectionCheckpointDenial>,
) -> Result<(PreparedHomeCheckpoint, RelationalCheckpointStaging), ApplicationHomeCheckpointDenial>
{
    use ApplicationHomeCheckpointDenial as Denial;
    let world = world
        .prepare_home_checkpoint(execution)
        .map_err(Denial::WorldReadmission)?;
    let signal = signal
        .capture(execution)
        .map_err(|cause| Denial::Signal(Box::new(cause)))?;
    let forks = owner
        .forks
        .get()
        .and_then(std::sync::Weak::upgrade)
        .ok_or_else(|| Denial::Forks(Box::new(crate::HomeForkDenial::OwnerUnavailable)))?;
    let forks = forks
        .checkpoint(execution)
        .map_err(|cause| Denial::Forks(Box::new(cause)))?;
    let custody = owner
        .branch_custody
        .get()
        .and_then(std::sync::Weak::upgrade)
        .ok_or_else(|| {
            Denial::BranchCustody(Box::new(crate::HomeBranchCustodyDenial::OwnerUnavailable))
        })?;
    let custody = custody
        .checkpoint(&world, execution)
        .map_err(|cause| Denial::BranchCustody(Box::new(cause)))?;
    capture_after_world(
        serving,
        execution,
        world,
        (signal, (&forks.bytes, &custody.bytes)),
        native,
    )
}

/// Opens the attempt's staging session, captures into it, and releases it
/// if the attempt is refused before publication.
fn capture_after_world(
    serving: &ServingPhysicalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    world: worth_runtime_world::facade::PreparedWorldCheckpoint,
    sections: (
        worth_signal::facade::durability::SignalAuthoredHomeImage,
        (&[u8], &[u8]),
    ),
    native: impl FnOnce(
        worth_foundational::facade::HomeIdentity,
        [u64; 3],
        [u8; 32],
        &mut RelationalCheckpointStaging,
        &AnchoredRecords<'_>,
    ) -> Result<CapturedHomeRelationalSection, RelationalSectionCheckpointDenial>,
) -> Result<(PreparedHomeCheckpoint, RelationalCheckpointStaging), ApplicationHomeCheckpointDenial>
{
    let records = serving
        .anchored_records()
        .map_err(ApplicationHomeCheckpointDenial::Unavailable)?;
    let mut staging = super::chunk_staging::begin(serving, &records, execution)?;
    match capture_staged(
        serving,
        execution,
        world,
        sections,
        native,
        (&mut staging, &records),
    ) {
        Ok(prepared) => Ok((prepared, staging)),
        Err(refusal) => Err(super::chunk_staging::release(staging, &records, refusal)),
    }
}

fn capture_staged(
    serving: &ServingPhysicalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    world: worth_runtime_world::facade::PreparedWorldCheckpoint,
    (signal, query): (
        worth_signal::facade::durability::SignalAuthoredHomeImage,
        (&[u8], &[u8]),
    ),
    native: impl FnOnce(
        worth_foundational::facade::HomeIdentity,
        [u64; 3],
        [u8; 32],
        &mut RelationalCheckpointStaging,
        &AnchoredRecords<'_>,
    ) -> Result<CapturedHomeRelationalSection, RelationalSectionCheckpointDenial>,
    (staging, records): (&mut RelationalCheckpointStaging, &AnchoredRecords<'_>),
) -> Result<PreparedHomeCheckpoint, ApplicationHomeCheckpointDenial> {
    use ApplicationHomeCheckpointDenial as Denial;
    let image_denial =
        |cause| Denial::Native(RelationalSectionCheckpointDenial::AdmissionImage(cause));
    let (home, through, world_digest) = world
        .home_admission_coordinates(execution)
        .map_err(image_denial)?;
    let native = native(home, through, world_digest, staging, records).map_err(Denial::Native)?;
    let image = native.admission_image();
    let companion = world
        .capture_home_admission_companion(image, execution)
        .map_err(image_denial)?;
    let native = native
        .bind_home_admission_section(companion.bytes(), execution)
        .map_err(Denial::Native)?;
    // Native owns the actual read-custody fence BEFORE reading the anchor.
    let (previous, anchor_generation) = super::read_with_anchor_generation(serving, execution)?;
    super::chunk_staging::require_generation(staging, anchor_generation)?;
    validate_previous(&native, &world, previous.as_ref(), execution)?;
    frame(
        native,
        world,
        (&signal, query),
        (previous.as_ref(), staging, records),
        anchor_generation,
        serving.ordered_journal_batch_bytes(),
        execution,
    )
}

fn validate_previous(
    native: &PreparedCompleteRelationalSection,
    world: &worth_runtime_world::facade::PreparedWorldCheckpoint,
    previous: Option<&super::SelectedHomeManifest>,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<(), ApplicationHomeCheckpointDenial> {
    use ApplicationHomeCheckpointDenial as Denial;
    if let Some(previous) = previous {
        world
            .validate_previous_selected(previous.world(), execution)
            .map_err(Denial::WorldReadmission)?;
        native
            .validate_previous(previous.relational().0)
            .map_err(Denial::Native)?;
    }
    Ok(())
}

fn frame(
    native: PreparedCompleteRelationalSection,
    world: worth_runtime_world::facade::PreparedWorldCheckpoint,
    (signal, query): (
        &worth_signal::facade::durability::SignalAuthoredHomeImage,
        (&[u8], &[u8]),
    ),
    (previous, staging, records): (
        Option<&super::SelectedHomeManifest>,
        &mut RelationalCheckpointStaging,
        &AnchoredRecords<'_>,
    ),
    generation: u64,
    maximum_inline_bytes: u64,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<PreparedHomeCheckpoint, ApplicationHomeCheckpointDenial> {
    use ApplicationHomeCheckpointDenial as Denial;
    let (mut members, member_memory) = native
        .stage_publication_members(
            previous.map_or(&[], |manifest| manifest.members()),
            (staging, records),
            crate::open::physical_admission::active_budget().max_chunk_bytes(),
            execution,
        )
        .map_err(Denial::Native)?;
    let size = super::manifest::HEADER_BYTES
        .checked_add(native.admission_section_len())
        .and_then(|size| size.checked_add(world.bytes().len()))
        .and_then(|size| size.checked_add(signal.as_bytes().len()))
        .and_then(|size| {
            size.checked_add(
                super::manifest::QUERY_SECTION_HEADER_BYTES + query.0.len() + query.1.len(),
            )
        })
        .filter(|size| *size <= 1 << 30)
        .ok_or(Denial::SizeLimit)?;
    let payload = crate::frame_encoding::encode(size, execution, |bytes| {
        super::manifest::emit(
            &native.admission_section(),
            world.bytes(),
            signal.as_bytes(),
            query,
            bytes,
        )
    })
    .map_err(Denial::Execution)?;
    let (payload, transport_memory) = super::manifest_transport::prepare(
        payload,
        &mut members,
        maximum_inline_bytes,
        (staging, records),
        execution,
    )?;
    let identity = publication_identity(&payload.bytes, generation, execution)?;
    Ok(PreparedHomeCheckpoint {
        native,
        world,
        payload,
        members,
        member_memory,
        transport_memory,
        generation,
        identity,
    })
}
fn publication_identity(
    bytes: &[u8],
    previous: u64,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<super::owner::HomeManifestPublication, ApplicationHomeCheckpointDenial> {
    use sha2::{Digest, Sha256};
    use ApplicationHomeCheckpointDenial as Denial;
    let generation = previous.checked_add(1).ok_or(Denial::SizeLimit)?;
    let mut digest = Sha256::new();
    for chunk in bytes.chunks(64 << 10) {
        execution
            .run_native_with_checkpoint(|context| context.checkpoint(chunk.len() as u64))
            .map_err(Denial::Execution)?
            .0
            .map_err(|stop| Denial::Execution(worth_execution::WorkCeilingDenial::Stopped(stop)))?;
        digest.update(chunk);
    }
    Ok(super::owner::HomeManifestPublication {
        generation,
        payload_sha256: digest.finalize().into(),
        payload_bytes: bytes.len(),
    })
}
