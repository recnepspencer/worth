use crate::publication::cdc::data::{
    SubscriberCheckpoint, SubscriberStreamBatch, SubscriberStreamFailure,
};
use crate::publication::cdc::planning::checkpoint_basis_from_patch_position;
use crate::runtime::RelationalRuntime;
use worth_relational_publication::internal_port::publication::cdc::data::subscriber_checkpoint::SubscriberCheckpointOwnerPort as _;

pub(crate) fn execute_subscriber_stream(
    runtime: &RelationalRuntime,
    plan: crate::publication::cdc::data::SubscriberRecoveryPlan,
    diagnostics: Vec<crate::diagnostics::data::RelationalDiagnosticArtifact>,
) -> Result<SubscriberStreamBatch, SubscriberStreamFailure> {
    let continuation_assessment = &plan.continuation_assessment;
    let patches = plan
        .selected_envelopes
        .iter()
        .map(|commit| commit.published_patch())
        .collect::<Vec<_>>();
    let next_checkpoint = patches
        .last()
        .and_then(|patch| checkpoint_basis_from_patch_position(runtime, patch.position));
    let next_checkpoint = next_checkpoint.map(|basis| {
        let descriptor_semantics_version = continuation_assessment
            .normalized_continuation_proof()
            .descriptor_semantics_version();
        SubscriberCheckpoint::from_basis_with_assessment(
            basis,
            plan.request.subscriber_contract().contract_id.clone(),
            continuation_assessment,
            descriptor_semantics_version,
        )
    });
    let latest_commit_id = runtime.history().latest_canonical_commit_id();

    Ok(SubscriberStreamBatch {
        resumed_from: plan.request.checkpoint().cloned(),
        next_checkpoint,
        latest_available_checkpoint: plan.latest_available_checkpoint,
        recovery_decision: plan.decision,
        latest_commit_id,
        continuation: continuation_assessment.clone(),
        patches,
        diagnostics,
    })
}
