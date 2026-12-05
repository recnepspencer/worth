//! Original Native source eligibility precedes every descriptor/incarnation effect.
mod prefixes;
mod prepared;
pub(super) mod record_format;
use super::ApplicationHomeOpenRefusal as Denial;
use crate::checkpoint::{SelectedHomeManifest, SelectedHomeSource};
use prepared::PreparedNativeOpeningInput;
use std::sync::Arc;
use worth_execution::{
    ExecutionArray, ExecutionImmutableBytes, ExecutionRequest, ExecutionRequestArrayBuilder,
};
use worth_relational::facade::{
    branch::RelationalBranchTransitionSequence, durability::RelationalDurableReadBounds,
    publication::PatchStreamPosition,
};
use worth_store::physical_runtime::{RecoveryStorePresence, ServingPhysicalRuntime};
use worth_store_ordered_journal::facade::{
    OrderedJournalName, RELATIONAL_BRANCH_TRANSITIONS, RELATIONAL_CANONICAL_COMMITS,
};

pub(super) fn prepare(
    serving: &Arc<ServingPhysicalRuntime>,
    home: worth_foundational::facade::HomeIdentity,
    origin: RecoveryStorePresence,
    source: &SelectedHomeSource,
    selected: Option<&SelectedHomeManifest>,
    request: &ExecutionRequest<'_, '_>,
    #[cfg(feature = "certification-test-authority")] observer: &mut Option<
        Box<
            dyn Fn(PatchStreamPosition, worth_store_relational::RelationalStoreColdReadCounters)
                + Send
                + Sync,
        >,
    >,
) -> Result<PreparedNativeOpeningInput, Denial> {
    use worth_store_relational::RelationalHomeSourcePreparation as Preparation;
    match origin {
        RecoveryStorePresence::ProvenAbsent => {
            if selected.is_some() {
                return Err(Denial::Relational(
                    worth_store_relational::RelationalSectionReadmissionDenial::MalformedSection,
                ));
            }
            #[cfg(not(feature = "certification-test-authority"))]
            let prepared = Preparation::from_absent_home_read(serving.clone(), request);
            #[cfg(feature = "certification-test-authority")]
            let prepared = match observer.take() {
                Some(observer) => Preparation::from_absent_home_read_with_read_observer_for_test(
                    serving.clone(),
                    observer,
                    request,
                ),
                None => Preparation::from_absent_home_read(serving.clone(), request),
            };
            return prepared
                .map(PreparedNativeOpeningInput::Fresh)
                .map_err(Denial::Relational);
        }
        RecoveryStorePresence::ExistingArtifacts => {}
    }
    #[cfg(not(feature = "certification-test-authority"))]
    let preparation = prepare_original(serving, selected, request);
    #[cfg(feature = "certification-test-authority")]
    let preparation = match observer.take() {
        Some(observer) => Preparation::from_original_home_read_with_read_observer_for_test(
            serving.clone(),
            selected.map(|image| image.relational_read()),
            request,
            observer,
        )
        .map_err(Denial::Relational),
        None => prepare_original(serving, selected, request),
    };
    let preparation = preparation?;
    if let Some(selected) = selected {
        validate_selected_checkpoint(&preparation, selected, home, request)?;
    }
    let covered = preparation.coverage();
    let canonical_name = OrderedJournalName::new(RELATIONAL_CANONICAL_COMMITS)
        .expect("closed Native canonical journal");
    let transitions_name = OrderedJournalName::new(RELATIONAL_BRANCH_TRANSITIONS)
        .expect("closed Native transition journal");
    let canonical_head = source
        .journal_head(serving, canonical_name, request)
        .map_err(Denial::Checkpoint)?;
    let transition_head = source
        .journal_head(serving, transitions_name, request)
        .map_err(Denial::Checkpoint)?;
    // Complete both version scans before retaining or reconstructing ANY tail body.
    prefixes::canonical(
        source,
        serving,
        canonical_name,
        covered[0],
        canonical_head,
        request,
    )?;
    prefixes::transitions(
        source,
        serving,
        transitions_name,
        covered[1],
        transition_head,
        request,
    )?;
    let canonical = tail(
        source,
        serving,
        canonical_name,
        covered[0],
        canonical_head,
        256 << 20,
        request,
    )?;
    let transitions = tail(
        source,
        serving,
        transitions_name,
        covered[1],
        transition_head,
        1 << 20,
        request,
    )?;
    let initial = source
        .native_initial_inputs(serving, request)
        .map_err(Denial::Checkpoint)?;
    PreparedNativeOpeningInput::existing(
        preparation,
        initial,
        canonical,
        transitions,
        RelationalDurableReadBounds {
            selected_checkpoint: selected.is_some(),
            canonical: PatchStreamPosition(canonical_head),
            transitions: RelationalBranchTransitionSequence(transition_head),
        },
        request,
    )
    .map_err(Denial::Execution)
}

fn admission_denial(
    cause: worth_relational::facade::durability::RelationalCheckpointAdmissionRefusal,
) -> Denial {
    Denial::Relational(
        worth_store_relational::RelationalSectionReadmissionDenial::AdmissionImage(cause),
    )
}

fn tail(
    source: &SelectedHomeSource,
    serving: &ServingPhysicalRuntime,
    name: OrderedJournalName,
    covered: u64,
    head: u64,
    limit: u64,
    request: &ExecutionRequest<'_, '_>,
) -> Result<ExecutionArray<ExecutionImmutableBytes>, Denial> {
    let count = head
        .checked_sub(covered)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or(Denial::Checkpoint(
            crate::ApplicationHomeCheckpointDenial::CoverageAheadOfJournal,
        ))?;
    let mut entries = ExecutionRequestArrayBuilder::allocate(*request, count).map_err(|cause| {
        Denial::Checkpoint(crate::ApplicationHomeCheckpointDenial::Payload(cause))
    })?;
    for offset in 0..count {
        let bytes = source
            .native_journal_payload(serving, name, covered + offset as u64 + 1, limit, request)
            .map_err(Denial::Checkpoint)?;
        entries.push(bytes).map_err(|cause| {
            Denial::Checkpoint(crate::ApplicationHomeCheckpointDenial::Payload(cause))
        })?;
    }
    entries
        .seal()
        .map_err(|cause| Denial::Checkpoint(crate::ApplicationHomeCheckpointDenial::Payload(cause)))
}

fn prepare_original(
    serving: &Arc<ServingPhysicalRuntime>,
    selected: Option<&SelectedHomeManifest>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<worth_store_relational::RelationalHomeSourcePreparation, Denial> {
    worth_store_relational::RelationalHomeSourcePreparation::from_original_home_read(
        serving.clone(),
        selected.map(|image| image.relational_read()),
        request,
    )
    .map_err(Denial::Relational)
}

fn validate_selected_checkpoint(
    preparation: &worth_store_relational::RelationalHomeSourcePreparation,
    selected: &SelectedHomeManifest,
    home: worth_foundational::facade::HomeIdentity,
    request: &ExecutionRequest<'_, '_>,
) -> Result<(), Denial> {
    let image = preparation.admission_image().ok_or_else(|| {
        admission_denial(
        worth_relational::facade::durability::RelationalCheckpointAdmissionRefusal::MissingArtifact,
    )
    })?;
    let companion = preparation.world_admission_companion().ok_or_else(|| {
        admission_denial(
        worth_relational::facade::durability::RelationalCheckpointAdmissionRefusal::MissingArtifact,
    )
    })?;
    worth_runtime_world::facade::WorldCheckpointSubject::validate_home_admission_companion(
        image,
        companion,
        selected.world(),
        home,
        request,
    )
    .map_err(admission_denial)
}
