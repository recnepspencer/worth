//! Observations derive from acknowledged prefixes and the SAME pending attempt.
use super::{
    owner::HomeCheckpointOwner, ApplicationHomeCheckpointDenial as Denial,
    ApplicationHomeCheckpointJournalObservation, ApplicationHomeCheckpointLimits,
    ApplicationHomeCheckpointRecovery,
};
use worth_execution::ExecutionRequest;
use worth_runtime_world::facade::WorldCheckpointPort;
use worth_store::physical_runtime::ServingPhysicalRuntime;

#[derive(Debug)]
pub struct ApplicationHomeCheckpointInspection {
    pub journals: [ApplicationHomeCheckpointJournalObservation; super::cadence::JOURNAL_COUNT],
    /// Actual canonical bodies from journal transport and selected checkpoint members.
    pub native_canonical_body_reads: u64,
    pub due: bool,
    pub pending: Option<ApplicationHomeCheckpointRecovery>,
}

pub(crate) fn inspect(
    serving: &ServingPhysicalRuntime,
    owner: &HomeCheckpointOwner,
    world: &WorldCheckpointPort,
    limits: ApplicationHomeCheckpointLimits,
    native_canonical_body_reads: u64,
    request: &ExecutionRequest<'_, '_>,
) -> Result<ApplicationHomeCheckpointInspection, Denial> {
    request.consult().map_err(Denial::Execution)?;
    let native = owner.acknowledged_native();
    let world = world.acknowledged_positions().map_err(Denial::World)?;
    let global = owner.global_coverage().ok_or(Denial::ReadSourceBusy)?;
    let reachability =
        super::cadence::reachability_coverage(serving).ok_or(Denial::ReadSourceBusy)?;
    let covered = super::cadence::coverage(native, world, global, reachability);
    let cadence = super::cadence::inspect(
        serving,
        covered,
        owner.uncovered_wal_bytes(serving),
        limits,
        request,
    )?;
    if let Some(memo) = super::cadence::CadenceMemo::after_inspection(serving, covered, &cadence) {
        owner.retain_cadence_memo(memo);
    }
    Ok(ApplicationHomeCheckpointInspection {
        journals: cadence.journals,
        native_canonical_body_reads,
        due: cadence.due,
        pending: owner.pending().map(|attempt| attempt.observation()),
    })
}
