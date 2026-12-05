//! Metered capture and verification of complete whole-result invalidation
//! footprints (combining result-set negative/related-record evidence with
//! returned-row positive projection evidence).
use super::{
    WorthQueryApplicationWholeResultLiveLease, WorthQueryApplicationWholeResultLiveOutcome,
};
use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationProjection;
use std::sync::Arc;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;

mod observations;
mod publication_authority;
mod routing;
use observations::retain_unique_observations;
pub(super) use publication_authority::WakeAuthorization;
use routing::LiveFactRecipe;
pub(super) use routing::PublicationTouchKeys;
use worth_relational::facade::{publication::PatchStreamPosition, transactions::CommitResult};
use worth_signal::facade::{runtime::ObservationTrigger, ObservationPolicy};

use worth_execution::ExecutionRequest;
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryRequestInterruption, WorthQueryRequestScope,
};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::snapshots::SnapshotHandle;
use worth_relational::facade::transactions::RelationalExecutionDenialCause as Cause;

use crate::domain_computation::primary_graph::application_query::observed_source::{
    SourceFactExpansionControl, WorthQueryObservedResultSet, WorthQueryObservedSource,
    WorthQuerySourceExpectationDenial, WorthQuerySourceExpectationDenialKind,
};
use crate::domain_computation::primary_graph::output_reuse::{
    first_moved_fact_in, RetainedFactStop, RetainedFactVerification,
};
use crate::domain_computation::primary_graph::source_facts::SourceFactsAllocation;
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationObservedFact as Fact, WorthQueryPrimaryGraphApplicationRuntime,
    WorthQueryPrimaryGraphLayout,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WholeResultFootprintStatus {
    /// The commit touched no observed fact.
    Untouched,
    /// Observed facts were rechecked and none moved.
    Rechecked,
    /// An observed fact moved.
    Invalidated,
}

impl WholeResultFootprintStatus {
    /// Whether `observation` delivers a commit with this footprint effect.
    pub(super) fn delivers_under(self, observation: ObservationPolicy) -> bool {
        match observation.trigger() {
            ObservationTrigger::Visited => true,
            ObservationTrigger::Recomputed => self != Self::Untouched,
            ObservationTrigger::MeaningfulChange => self == Self::Invalidated,
        }
    }
}

pub enum FootprintStop {
    Cancelled,
    DeadlineExceeded,
    Execution(Cause),
    Unavailable,
}

/// Complete deduplicated physical facts observed by one whole-result query
/// execution, carrying its own admitted memory reservation.
///
/// Complexity:
///   Capture: O(F log F) over F total result-set + row facts.
///   Verify:  O(T log F + M) selection over T commit touches and M matching
///            or unkeyable facts. Source loss uses complete verification.
pub struct WholeResultInvalidationRecipe {
    facts: Vec<Fact>,
    routing: LiveFactRecipe,
    _allocation: Arc<SourceFactsAllocation>,
}

pub(super) struct FootprintEvidence<'a, Query> {
    pub result_set: &'a WorthQueryObservedResultSet<Query>,
    pub row_sources: &'a [WorthQueryObservedSource<Query>],
    pub wake_authorization: Option<WakeAuthorization<'a>>,
}

impl WholeResultInvalidationRecipe {
    pub(super) fn capture<Query>(
        execution: &ExecutionRequest<'_, '_>,
        owner: Result<
            worth_runtime_bridge::facade::BridgeScopedRecipeOwner,
            worth_runtime_bridge::facade::BridgeLiveTouchDenial,
        >,
        layout: &WorthQueryPrimaryGraphLayout,
        subject: &str,
        request: &WorthQueryRequestScope,
        evidence: FootprintEvidence<'_, Query>,
    ) -> Result<Self, FootprintStop> {
        let FootprintEvidence {
            result_set,
            row_sources,
            wake_authorization,
        } = evidence;
        let owner = owner.map_err(|_| FootprintStop::Unavailable)?;
        check_interruption(request)?;
        let mut total_hint = 0_usize;
        let mut total_retained_payload_bytes = 0_u64;
        let mut max_peak_scratch_bytes = 0_u64;
        let mut upfront_work = 1_u64;
        for source in std::iter::once(result_set.source()).chain(row_sources.iter()) {
            let quote = source
                .fact_conversion_quote()
                .ok_or(FootprintStop::Execution(Cause::WorkCounterOverflow))?;
            total_hint = total_hint
                .checked_add(quote.fact_count)
                .ok_or(FootprintStop::Execution(Cause::WorkCounterOverflow))?;
            total_retained_payload_bytes = total_retained_payload_bytes
                .checked_add(quote.retained_payload_bytes)
                .ok_or(FootprintStop::Execution(Cause::ChargedBytesOverflow))?;
            max_peak_scratch_bytes = max_peak_scratch_bytes.max(quote.peak_scratch_bytes);
            upfront_work = upfront_work
                .checked_add(quote.conversion_work)
                .ok_or(FootprintStop::Execution(Cause::WorkCounterOverflow))?;
        }
        SourceFactsAllocation::work(execution, upfront_work).map_err(map_cause)?;

        let allocation = SourceFactsAllocation::open(execution).map_err(map_cause)?;
        // Permanently charge both retained Fact slots and all surviving field
        // path vectors / aspect & field strings on `allocation` so they outlive
        // `scratch` across the full lifetime of this footprint.
        allocation
            .claim_slice::<Fact>(execution, total_hint)
            .map_err(map_cause)?;
        if total_retained_payload_bytes > 0 {
            allocation
                .claim(execution, total_retained_payload_bytes)
                .map_err(map_cause)?;
        }
        let scratch = SourceFactsAllocation::open(execution).map_err(map_cause)?;
        if max_peak_scratch_bytes > 0 {
            scratch
                .claim(execution, max_peak_scratch_bytes)
                .map_err(map_cause)?;
        }
        let control = SourceFactExpansionControl::in_request(*execution, Some(request));

        let mut combined = Vec::new();
        combined
            .try_reserve_exact(total_hint)
            .map_err(|_| FootprintStop::Execution(Cause::AllocationFailed))?;
        let mut claimed_slots = total_hint;
        if combined.capacity() > claimed_slots {
            allocation
                .claim_slice::<Fact>(execution, combined.capacity() - claimed_slots)
                .map_err(map_cause)?;
            claimed_slots = combined.capacity();
        }
        let mut append = |source: &WorthQueryObservedSource<Query>| -> Result<(), FootprintStop> {
            check_interruption(request)?;
            let expanded = source
                .validated_facts(layout, subject, control)
                .map_err(map_expectation_denial)?;
            let needed = combined
                .len()
                .checked_add(expanded.len())
                .ok_or(FootprintStop::Execution(Cause::ChargedBytesOverflow))?;
            if needed > claimed_slots {
                allocation
                    .claim_slice::<Fact>(execution, needed - claimed_slots)
                    .map_err(map_cause)?;
                claimed_slots = needed;
            }
            if needed > combined.capacity() {
                combined
                    .try_reserve_exact(needed - combined.len())
                    .map_err(|_| FootprintStop::Execution(Cause::AllocationFailed))?;
                if combined.capacity() > claimed_slots {
                    allocation
                        .claim_slice::<Fact>(execution, combined.capacity() - claimed_slots)
                        .map_err(map_cause)?;
                    claimed_slots = combined.capacity();
                }
            }
            combined.extend(expanded);
            Ok(())
        };
        append(result_set.source())?;
        for row in row_sources {
            append(row)?;
        }
        drop(scratch);

        let facts = retain_unique_observations(execution, request, combined)?;
        let routing = LiveFactRecipe::capture(
            execution,
            request,
            &allocation,
            owner,
            &facts,
            wake_authorization,
        )?;
        Ok(Self {
            facts,
            routing,
            _allocation: allocation,
        })
    }

    pub(super) fn recipe_owner(&self) -> worth_runtime_bridge::facade::BridgeScopedRecipeOwner {
        self.routing.owner()
    }

    pub(super) fn publication_keys(&self) -> Option<Arc<PublicationTouchKeys>> {
        self.routing.publication_keys()
    }

    pub fn verify_at_snapshot(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        runtime: &RelationalRuntime,
        snapshot: &SnapshotHandle,
        request: &WorthQueryRequestScope,
        publication: Option<&CommitResult>,
        after: Option<PatchStreamPosition>,
    ) -> Result<WholeResultFootprintStatus, FootprintStop> {
        check_interruption(request)?;
        let selected = self
            .routing
            .select(execution, request, publication, after)?;
        let count = selected
            .as_ref()
            .map_or(self.facts.len(), |selected| selected.ordinals().len());
        SourceFactsAllocation::work(
            execution,
            u64::try_from(count)
                .map_err(|_| FootprintStop::Execution(Cause::WorkCounterOverflow))?,
        )
        .map_err(map_cause)?;
        let query_control = || match request.interruption() {
            None => Ok(()),
            Some(WorthQueryRequestInterruption::Cancelled) => Err(Cause::Cancelled),
            Some(WorthQueryRequestInterruption::DeadlineExceeded) => Err(Cause::DeadlineElapsed),
        };
        let mut verification =
            RetainedFactVerification::new(execution, runtime, snapshot, Some(&query_control));
        let moved = match &selected {
            Some(selected) => first_moved_fact_in(
                &mut verification,
                selected
                    .ordinals()
                    .iter()
                    .map(|&ordinal| &self.facts[ordinal]),
            ),
            None => first_moved_fact_in(&mut verification, self.facts.iter()),
        };
        match moved {
            Ok(None) if count == 0 => Ok(WholeResultFootprintStatus::Untouched),
            Ok(None) => Ok(WholeResultFootprintStatus::Rechecked),
            Ok(Some(_)) => Ok(WholeResultFootprintStatus::Invalidated),
            Err(stop) => Err(map_fact_stop(stop)),
        }
    }
}

fn check_interruption(request: &WorthQueryRequestScope) -> Result<(), FootprintStop> {
    match request.interruption() {
        None => Ok(()),
        Some(WorthQueryRequestInterruption::Cancelled) => Err(FootprintStop::Cancelled),
        Some(WorthQueryRequestInterruption::DeadlineExceeded) => {
            Err(FootprintStop::DeadlineExceeded)
        }
    }
}

fn map_cause(cause: Cause) -> FootprintStop {
    match cause {
        Cause::Cancelled => FootprintStop::Cancelled,
        Cause::DeadlineElapsed => FootprintStop::DeadlineExceeded,
        other => FootprintStop::Execution(other),
    }
}

fn map_expectation_denial(denial: WorthQuerySourceExpectationDenial) -> FootprintStop {
    if let Some(interruption) = denial.retention_interruption() {
        return match interruption {
            WorthQueryRequestInterruption::Cancelled => FootprintStop::Cancelled,
            WorthQueryRequestInterruption::DeadlineExceeded => FootprintStop::DeadlineExceeded,
        };
    }
    match denial.kind() {
        WorthQuerySourceExpectationDenialKind::WorkBudgetExceeded => {
            FootprintStop::Execution(Cause::WorkExhausted)
        }
        WorthQuerySourceExpectationDenialKind::PreparationMemoryExceeded => {
            FootprintStop::Execution(Cause::AllocationFailed)
        }
        WorthQuerySourceExpectationDenialKind::RetainedSourceStorageDenied => {
            if denial.execution_denial().is_some() {
                FootprintStop::Execution(Cause::WorkExhausted)
            } else if denial.allocation_denial().is_some() {
                FootprintStop::Execution(Cause::AllocationFailed)
            } else {
                FootprintStop::Unavailable
            }
        }
        _ => FootprintStop::Unavailable,
    }
}

fn map_fact_stop(stop: RetainedFactStop<'_>) -> FootprintStop {
    match stop {
        RetainedFactStop::Execution(cause) => map_cause(cause),
        RetainedFactStop::Interrupted(event) => match event.interruption() {
            worth_relational::facade::mvcc::RelationalOperationInterruption::Cancelled => {
                FootprintStop::Cancelled
            }
            worth_relational::facade::mvcc::RelationalOperationInterruption::TimedOut => {
                FootprintStop::DeadlineExceeded
            }
        },
        RetainedFactStop::Work => FootprintStop::Execution(Cause::WorkExhausted),
        RetainedFactStop::ManagedIndex(_)
        | RetainedFactStop::OutputObservation(_)
        | RetainedFactStop::Unavailable(_)
        | RetainedFactStop::Refused(_) => FootprintStop::Unavailable,
    }
}

#[cfg(test)]
mod tests;

impl<Schema, Query, Parameters, QueryResult, Principal, PrincipalIdentity, Scope>
    WorthQueryApplicationWholeResultLiveLease<
        '_,
        Schema,
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
    >
where
    Schema: ApplicationSchema,
    QueryResult: WorthQueryApplicationProjection<Schema, Query>,
{
    pub(super) fn verify_batch_footprint(
        &mut self,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        execution: &ExecutionRequest<'_, '_>,
        product: &crate::basis::WorthQueryProductObservationLease,
        request: &WorthQueryRequestScope,
        publication: Option<&CommitResult>,
    ) -> Result<
        WholeResultFootprintStatus,
        WorthQueryApplicationWholeResultLiveOutcome<Query, QueryResult>,
    > {
        let basis = runtime
            .retain_product_application_basis(execution, product.observation())
            .map_err(|cause| self.handle_basis_admission_denial(cause))?;
        let status = {
            let Some(footprint) = self.footprint.as_ref() else {
                let _ = basis.release();
                return Err(WorthQueryApplicationWholeResultLiveOutcome::Closed);
            };
            runtime
                .primary_provider
                .graph_ref()
                .with_runtime(execution, |relational| {
                    footprint.verify_at_snapshot(
                        execution,
                        relational,
                        basis.snapshot_handle(),
                        request,
                        publication,
                        self.resume_basis.map(|basis| basis.position),
                    )
                })
        };
        let released = basis.release().released();
        if !released {
            return Err(
                self.terminate_outcome(WorthQueryApplicationWholeResultLiveOutcome::Unavailable)
            );
        }
        status.map_err(|stop| self.handle_footprint_stop(stop))
    }
}
