use super::super::staging_cost::preflight_staging_cost;
use super::super::*;

pub(super) struct PendingProjectionBasis<'plan> {
    pub(super) checkpoint: Option<PhysicalCheckpointIdentity>,
    pub(super) source_generation: u64,
    pub(super) staging_generation: u64,
    pub(super) projections: Vec<&'plan worth_store_recovery_physics::PhysicalRedoProjection>,
    pub(super) source_copies: Vec<&'plan worth_store_recovery_physics::PhysicalExtentCopyAdmission>,
    pub(super) allocated_bytes: u64,
}

pub(super) fn admit<'plan>(
    selection: &PhysicalSourceSelection,
    fates: &ReconciledOperationFates,
    redo: &'plan ImmutablePhysicalRedoPlan,
    historical_consumed: &HistoricalConsumedOperationSet,
    maximum_staging_bytes: u64,
    maximum_dirty_frames: u64,
    allowance: &mut PlanningResidentAllowance,
) -> Result<PendingProjectionBasis<'plan>, ExecutionBasisDenial> {
    let checkpoint = selection
        .checkpoint()
        .map(|checkpoint| checkpoint.checkpoint().source().identity());
    let source_generation = selection.root().selected().selector().root_generation();
    let projections = pending_projections(fates, redo, historical_consumed, allowance)?;
    let staging_generation = terminal_generation(source_generation, projections.iter().copied())?;
    // An unpublished run materializes only its terminal root. Member-local
    // allocation quotes describe roots this recovery never builds.
    let root_bytes = if source_generation.checked_add(1) == Some(staging_generation) {
        projections
            .iter()
            .try_fold(0_u64, |total, projection| {
                total.checked_add(
                    projection
                        .materialization()
                        .root_state()
                        .root_publication_allocation_bytes(),
                )
            })
            .ok_or(ExecutionBasisDenial::Invalid)?
    } else {
        0
    };
    let mut allocated_bytes = preflight_staging_cost(
        &projections,
        root_bytes,
        maximum_staging_bytes,
        maximum_dirty_frames,
        allowance,
    )?;
    let source_copies = pending_source_copies(selection, redo, allowance)?;
    for copy in &source_copies {
        let intent = copy.recipe().intent();
        let frames = u64::from(intent.chunk_count()) + 1;
        let charge = copy
            .projection()
            .root_state()
            .root_publication_allocation_bytes()
            .checked_add(u64::from(intent.maximum_frame_bytes()) * 4)
            .and_then(|bytes| {
                bytes.checked_add(
                    frames
                        * (std::mem::size_of::<crate::entry::PhysicalRecoveryStagingSettlement>()
                            as u64
                            + 256),
                )
            })
            .ok_or(ExecutionBasisDenial::Invalid)?;
        allocated_bytes = allocated_bytes
            .checked_add(charge)
            .ok_or(ExecutionBasisDenial::Invalid)?;
        if allocated_bytes > maximum_staging_bytes {
            return Err(ExecutionBasisDenial::StagingBytes {
                observed: allocated_bytes,
            });
        }
    }
    Ok(PendingProjectionBasis {
        checkpoint,
        source_generation,
        staging_generation,
        projections,
        source_copies,
        allocated_bytes,
    })
}

/// Validates the WAL-order chain in one traversal. Consecutive generations
/// are possible only for ordinary singleton groups whose roots stayed local:
/// appends and covered sealed-page repacks, whose page removals fold into the
/// chain's last-writer materialization like any other update.
fn terminal_generation<'plan>(
    selected: u64,
    projections: impl Iterator<Item = &'plan worth_store_recovery_physics::PhysicalRedoProjection>,
) -> Result<u64, ExecutionBasisDenial> {
    use worth_store_physical_format::PersistedPhysicalRecoveryOperation as Operation;
    let mut source = selected;
    let mut ordinary = true;
    for projection in projections {
        let next = projection.materialization().source_root_generation();
        if next != source {
            if source.checked_add(1) != Some(next) || !ordinary {
                return Err(ExecutionBasisDenial::Invalid);
            }
            source = next;
        }
        ordinary &= projection.group().member_count() == 1
            && match projection.materialization().operation() {
                Operation::None | Operation::SealedPagesVacated => true,
                Operation::RecordAnchorsAdvanced(advance) => advance.released().is_empty(),
                _ => false,
            }
            && projection.semantics_admitted_redo_sha256().is_some();
    }
    if source != selected && !ordinary {
        return Err(ExecutionBasisDenial::Invalid);
    }
    source.checked_add(1).ok_or(ExecutionBasisDenial::Invalid)
}

fn pending_projections<'plan>(
    fates: &ReconciledOperationFates,
    redo: &'plan ImmutablePhysicalRedoPlan,
    historical_consumed: &HistoricalConsumedOperationSet,
    allowance: &mut PlanningResidentAllowance,
) -> Result<Vec<&'plan worth_store_recovery_physics::PhysicalRedoProjection>, ExecutionBasisDenial>
{
    // The projections carry the input WAL fates. Page observation can promote
    // those fates, so pending work uses the reconciled roster.
    let mut indexed = allowance.reserve(fates.operations().len())?;
    indexed.extend(
        fates
            .operations()
            .iter()
            .enumerate()
            .map(|(ordinal, fate)| (fate.identity().idempotency(), ordinal, fate.fate())),
    );
    indexed.sort_unstable_by_key(|entry| (entry.0, entry.1));
    let mut result = allowance.reserve(redo.projections().len())?;
    for projection in redo.projections() {
        let operation = projection.operation();
        let index = indexed.partition_point(|entry| entry.0 < operation);
        let fate = indexed
            .get(index)
            .filter(|entry| entry.0 == operation)
            .ok_or(ExecutionBasisDenial::Invalid)?
            .2;
        if fate == worth_store_recovery_physics::RecoveryOperationFate::Indeterminate
            && !historical_consumed.contains(operation)
        {
            result.push(projection);
        }
    }
    let scratch = PlanningResidentAllowance::vector_bytes(&indexed)?;
    drop(indexed);
    allowance.release(scratch);
    Ok(result)
}

pub(crate) fn pending_candidate_generation(
    selection: &PhysicalSourceSelection,
    fates: &ReconciledOperationFates,
    redo: &ImmutablePhysicalRedoPlan,
    historical_consumed: &HistoricalConsumedOperationSet,
    allowance: &mut PlanningResidentAllowance,
) -> Result<Option<u64>, ExecutionBasisDenial> {
    let selected = selection.root().selected().selector().root_generation();
    let pending = pending_projections(fates, redo, historical_consumed, allowance)?;
    let mut has_copies = false;
    for copy in redo.source_copies() {
        has_copies |= source_copy_pending(selection, copy)?;
    }
    let candidate = if pending.is_empty() && !has_copies {
        None
    } else {
        let generation = terminal_generation(selected, pending.iter().copied())?;
        if has_copies && selected.checked_add(1) != Some(generation) {
            return Err(ExecutionBasisDenial::Invalid);
        }
        Some(generation)
    };
    let scratch = PlanningResidentAllowance::vector_bytes(&pending)?;
    drop(pending);
    allowance.release(scratch);
    Ok(candidate)
}

fn pending_source_copies<'a>(
    selection: &PhysicalSourceSelection,
    redo: &'a ImmutablePhysicalRedoPlan,
    allowance: &mut PlanningResidentAllowance,
) -> Result<Vec<&'a worth_store_recovery_physics::PhysicalExtentCopyAdmission>, ExecutionBasisDenial>
{
    let mut count = 0_usize;
    for copy in redo.source_copies() {
        count += usize::from(source_copy_pending(selection, copy)?);
    }
    let mut pending = allowance.reserve(count)?;
    for copy in redo.source_copies() {
        if source_copy_pending(selection, copy)? {
            pending.push(copy);
        }
    }
    Ok(pending)
}

fn source_copy_pending(
    selection: &PhysicalSourceSelection,
    copy: &worth_store_recovery_physics::PhysicalExtentCopyAdmission,
) -> Result<bool, ExecutionBasisDenial> {
    if copy.fate() != worth_store_recovery_physics::RecoveryOperationFate::Indeterminate {
        return Ok(false);
    }
    let generation = selection.root().selected().selector().root_generation();
    let source = copy.projection().source_root_generation();
    let intent = copy.recipe().intent();
    if source
        .checked_add(1)
        .is_some_and(|result| generation > result)
    {
        // Completion verified either the exact durable Published resolution
        // or the canonical historical root and retained copy bytes. Neither
        // historical posture needs another publication replay.
        return Ok(false);
    }
    let expected = if generation == source {
        intent.source()
    } else if source.checked_add(1) == Some(generation) {
        intent.destination()
    } else {
        return Err(ExecutionBasisDenial::Invalid);
    };
    if !selection
        .page_facts()
        .placements()
        .contains(&CurrentPhysicalRecordPlacement::Extent(expected))
    {
        return Err(ExecutionBasisDenial::Invalid);
    }
    Ok(generation == source)
}
