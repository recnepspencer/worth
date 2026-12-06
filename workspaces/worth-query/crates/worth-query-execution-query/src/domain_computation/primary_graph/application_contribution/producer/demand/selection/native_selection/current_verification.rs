//! Native liveness, producing build, source facts and witness form one verdict.
use super::*;
mod owned_publication;
use crate::domain_computation::primary_graph::output_lineage::current_output::retained_candidates::WorthQueryRetainedOutputCandidate;

pub fn verify<Schema, Family>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    selected: &crate::domain_computation::primary_graph::WorthQuerySelectedProductOperation<
        '_,
        Schema,
    >,
    source: &WorthQueryObservedSource<FamilySourceQuery<Schema, Family>>,
    live_candidates: &[(
        WorthQueryRetainedOutputCandidate,
        worth_relational::facade::identity::EntityId,
    )],
) -> Result<Vec<(bool, bool)>, WorthQueryOutputDemandDenial>
where
    Schema: ApplicationSchema + 'static,
    Family: WorthQueryProducerOutputFamily<Schema>,
{
    let truth = runtime.read_truth();
    let view = truth
        .project_snapshot(
            selected
                .request_basis()
                .application_basis()
                .snapshot_handle(),
        )
        .ok_or_else(|| {
            WorthQueryOutputDemandDenial::new(
                WorthQueryOutputDemandDenialKind::RetainedBasisUnavailable,
                Family::IDENTITY,
            )
        })?;
    let navigated = selected.product().observation().is_workspace_navigation();
    let mut current = Vec::with_capacity(live_candidates.len());
    for (candidate, entity) in live_candidates {
        let live = retained_liveness::read(execution, &view, *entity)?
            && (!navigated
                || owned_publication::matches::<Schema, Family>(
                    application,
                    execution,
                    runtime,
                    selected.product().relational_basis(),
                    candidate,
                )?);
        let navigated_owned = live
            && navigated
            && candidate
                .required_publication
                .as_ref()
                .is_some_and(|prior| {
                    prior.meaning().source_epoch.bytes() == &source.checkpoint_identity().bytes()
                })
            && candidate.consumed_outputs.is_empty();
        let identity_current = navigated_owned
            || source_identity_matches(
                candidate,
                source.idempotency_identity(),
                source.checkpoint_identity(),
            )
            || candidate
                .matches_published_source(execution, source)
                .map_err(|cause| {
                    selected_basis::selection_lookup_denial(
                        worth_relational::facade::mvcc::CompanionPreflightStop::Execution(cause),
                        Family::IDENTITY,
                    )
                })?;
        // The source facts and the performed output witness are
        // one fact set: either half moving ends exact reuse, and a
        // live output selects Preserve. Checkpoints state the output half among their
        // facts. A row of this runtime proves it by a sealed
        // witness and a settlement the cutoff verifies: one the
        // cutoff declines is not exact. A settlement it verifies
        // in full is compared below like any other.
        let witness = candidate
            .native_output_witness
            .as_ref()
            .and_then(|witness| witness.get());
        let proven = live
            && (navigated_owned && witness.is_some()
                || origin_is_verified(
                    application,
                    runtime,
                    selected
                        .request_basis()
                        .application_basis()
                        .snapshot_handle(),
                    candidate,
                )?);
        // Existing live output determines Preserve even when its producing
        // build cannot reuse. Identity never substitutes for native liveness.
        let implementation_current =
            implementation_matches::<Schema, Family>(application, candidate)?;
        let facts_current = implementation_current
            && proven
            && matches!(
                compare_retained_output_dependencies(
                    execution,
                    runtime,
                    selected
                        .request_basis()
                        .application_basis()
                        .snapshot_handle(),
                    identity_current,
                    candidate.observed_source_facts.as_deref(),
                )?,
                OutputDependencySelection::Reuse
            )
            && matches!(
                compare_retained_output_witness(
                    execution,
                    runtime,
                    selected
                        .request_basis()
                        .application_basis()
                        .snapshot_handle(),
                    witness,
                )?,
                OutputDependencySelection::Reuse
            );
        current.push((live, facts_current));
    }
    Ok::<_, WorthQueryOutputDemandDenial>(current)
}

pub mod applied;
pub use applied::VerifiedAppliedParent;
fn source_identity_matches(
    candidate: &WorthQueryRetainedOutputCandidate,
    runtime: worth_query_execution_contracts::facade::WorthQueryRuntimeSourceIdentity,
    checkpoint: crate::domain_computation::primary_graph::application_query::WorthQueryCheckpointSourceIdentity,
) -> bool {
    use crate::domain_computation::primary_graph::output_lineage::RecordedSourceIdentity;
    candidate
        .source_identity
        .is_some_and(|identity| match identity {
            RecordedSourceIdentity::Runtime(original) => original == runtime,
            RecordedSourceIdentity::Checkpoint(original) => original == checkpoint,
        })
}
fn implementation_matches<S: ApplicationSchema + 'static, F: WorthQueryProducerOutputFamily<S>>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    candidate: &WorthQueryRetainedOutputCandidate,
) -> Result<bool, WorthQueryOutputDemandDenial> {
    let (_, installed) = application
        .installed_producers
        .select_exact::<F>(candidate.binding)?;
    Ok(candidate.producing_implementation.is_some_and(|original| {
        original
            == worth_relational::facade::mvcc::RequiredOutputProducingImplementation::new(
                installed.edition.build_identity(),
                installed.edition.digest(),
            )
    }))
}
fn origin_is_verified<S: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    runtime: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    candidate: &WorthQueryRetainedOutputCandidate,
) -> Result<bool, WorthQueryOutputDemandDenial> {
    use crate::domain_computation::primary_graph::output_lineage::RecordedSourceIdentity;
    match candidate.source_identity {
        Some(RecordedSourceIdentity::Checkpoint(_)) => Ok(true),
        _ => Ok(candidate
            .native_output_witness
            .as_ref()
            .and_then(|witness| witness.get())
            .is_some()
            && retained_output_settlement_is_verified(
                runtime,
                snapshot,
                candidate.verification_requirement,
                &candidate.settlement_identity,
                &application
                    .primary_provider
                    .graph_ref()
                    .source_owner_ref()
                    .invalidation_owner,
            )?),
    }
}
pub fn exact_source_contract<S: ApplicationSchema>(
    candidate: &WorthQueryRetainedOutputCandidate,
    installed: &crate::domain_computation::primary_graph::application_contribution::producer::registry::InstalledProducerProvider<S>,
) -> bool {
    matches!(candidate.source_identity, Some(crate::domain_computation::primary_graph::output_lineage::RecordedSourceIdentity::Checkpoint(_)))
        || installed.declaration.input_reuse.is_some_and(|contract| contract.determinism() == worth_foundational::facade::DeterminismContract::CanonicalBitwise)
}

/// An exact performed source can deliver its original committed Ready.
pub(super) fn has_committed_ready<S, F>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    source: &WorthQueryObservedSource<FamilySourceQuery<S, F>>,
    observation: &crate::basis::WorthQueryProductBranchReadIdentity,
    scope: worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding,
    candidate: &WorthQueryRetainedOutputCandidate,
    selected: &WorthQuerySelectedApplicationProducer,
) -> bool
where
    S: ApplicationSchema,
    F: WorthQueryProducerOutputFamily<S>,
{
    if !selected.reuses_live_output_only {
        return false;
    }
    let Some(epoch) = source.output_source_epoch() else {
        return false;
    };
    let key = crate::domain_computation::primary_graph::application_output_demand::WorthQueryOutputDemandKey::new(
        F::IDENTITY, selected.identity.clone(), selected.applicability, epoch,
    );
    application
        .outputs
        .output_demands
        .committed_required_ready(
            &key,
            scope,
            observation.lifecycle_incarnation(),
            candidate.correspondence.as_ref(),
            &candidate.idempotency_key_identity,
        )
        .is_some()
}
