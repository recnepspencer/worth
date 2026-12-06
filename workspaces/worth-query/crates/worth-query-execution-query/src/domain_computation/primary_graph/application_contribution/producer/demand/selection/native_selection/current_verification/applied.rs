//! Existing outputs verified at this exact proposed edit, never Current or settlement.
use super::*;
use crate::domain_computation::primary_graph::application_contribution::producer::execution::denial::candidate_support_denied;
use crate::domain_computation::primary_graph::application_attempt::retained_decision_facts::StorageControl;
use crate::domain_computation::primary_graph::application_checkpoint::facts::{
    FactPayload, FactSequence,
};
use crate::domain_computation::primary_graph::application_query::AppliedQuerySource;
use crate::domain_computation::primary_graph::WorthQueryApplicationObservedFact as Fact;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial as AttemptDenial;
use worth_relational::facade::{
    identity::EntityId,
    runtime::{RelationalAppliedCandidateReadIdentity, RelationalPinnedRead, RelationalRuntime},
    snapshots::SnapshotHandle,
};
mod expectations;
mod qualification;
type Pin = RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>;
pub struct VerifiedAppliedParent {
    publication: Option<worth_relational::facade::mvcc::RelationalRequiredOutputPublication>,
    source: EntityId,
    partition: [u8; 32],
    family: &'static str,
    pin: Pin,
    facts: FactPayload,
    read: Option<crate::domain_computation::primary_graph::provider::ParentRead>,
}
impl VerifiedAppliedParent {
    /// The retention a coupled assembly read this parent as, once retained.
    pub fn read(&self) -> Option<crate::domain_computation::primary_graph::provider::ParentRead> {
        self.read
    }
    pub fn retained_as(
        &mut self,
        read: crate::domain_computation::primary_graph::provider::ParentRead,
    ) {
        self.read = Some(read);
    }
    pub fn publication(
        &self,
    ) -> Option<&worth_relational::facade::mvcc::RelationalRequiredOutputPublication> {
        self.publication.as_ref()
    }
    pub fn source(&self) -> EntityId {
        self.source
    }
    pub fn family(&self) -> &'static str {
        self.family
    }
    /// Whether `route` is this output's route: the family, scope root and
    /// source partition this parent was verified against, published or not.
    pub fn has_route(
        &self,
        route: &worth_relational::facade::mvcc::RequiredOutputPublicationMeaning,
    ) -> bool {
        route.family == self.family
            && route.source_scope == self.source
            && route.source_partition.bytes() == &self.partition
    }
    pub fn pin(&self) -> &Pin {
        &self.pin
    }
    /// The verification's retained proofs.
    pub fn facts(&self) -> impl Iterator<Item = &Fact> {
        self.facts.iter()
    }
    pub fn changed_fact(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &RelationalRuntime,
        before: &SnapshotHandle,
        earlier: &Pin,
        image: &Pin,
    ) -> Result<Option<&Fact>, AttemptDenial> {
        for fact in self.facts.iter() {
            if !fact.support_equal_after_own_effect(execution, runtime, before, earlier, image)? {
                return Ok(Some(fact));
            }
        }
        Ok(None)
    }
}
impl<S: ApplicationSchema + 'static> WorthQueryPrimaryGraphApplicationRuntime<S> {
    pub fn verify_applied_output_parent<F: WorthQueryProducerOutputFamily<S>>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        request: &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
        before: &crate::basis::WorthQueryProductBranchLease,
        pin: &Pin,
        source: &AppliedQuerySource<FamilySourceQuery<S, F>, FamilySourceValue<S, F>>,
        prior: Option<&worth_relational::facade::mvcc::RelationalRequiredOutputPublication>,
    ) -> Result<Option<VerifiedAppliedParent>, WorthQueryOutputDemandDenial> {
        if source.candidate.qualification() != pin.candidate_identity().qualification()
            || pin.candidate_identity().proposal().branch_observation()
                != before.relational_basis().reference()
        {
            return Err(WorthQueryOutputDemandDenial::new(
                WorthQueryOutputDemandDenialKind::ForeignSource,
                F::IDENTITY,
            ));
        }
        let graph = &self.primary_provider.graph_ref();
        let bindings = self.installed_producers.family_output_bindings::<F>();
        let observation = before.observation();
        let read_identity =
            crate::basis::WorthQueryProductBranchReadIdentity::from_observation(observation);
        let scope = worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding::from_entity(source.root());
        let mut lineage = graph
            .output_lineage_ref()
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        self.record_recovered_output_candidates(
            Some(execution),
            source.partition(),
            &source.checkpoint_identity(),
            &read_identity,
            scope,
            &bindings,
            &mut lineage,
        )
        .map_err(|stop| selected_basis::selection_lookup_denial(stop, F::IDENTITY))?;
        use crate::domain_computation::primary_graph::output_lineage::owned_selection::OutputPublicationSelection;
        let selection = match prior {
            Some(prior) => OutputPublicationSelection::Owned {
                publication: Some(prior.clone()),
                layout: graph.layout_ref(),
            },
            None => OutputPublicationSelection::Latest,
        };
        let mut candidates = lineage
            .selected_retained_output_candidates(
                self.authority_identity().as_u64(),
                &self.installed_schema.binding_identity(),
                scope,
                observation.lifecycle_incarnation(),
                observation.reference_generation().get(),
                &bindings,
                source.partition(),
                execution,
                &selection,
            )
            .map_err(|stop| selected_basis::selection_lookup_denial(stop, F::IDENTITY))?;
        if candidates.is_empty()
            && self
                .readmit_owned_output_candidate(
                    execution,
                    observation,
                    scope,
                    source.partition(),
                    &bindings,
                    &selection,
                    &mut lineage,
                )
                .map_err(|stop| selected_basis::selection_lookup_denial(stop, F::IDENTITY))?
        {
            candidates = lineage
                .selected_retained_output_candidates(
                    self.authority_identity().as_u64(),
                    &self.installed_schema.binding_identity(),
                    scope,
                    observation.lifecycle_incarnation(),
                    observation.reference_generation().get(),
                    &bindings,
                    source.partition(),
                    execution,
                    &selection,
                )
                .map_err(|stop| selected_basis::selection_lookup_denial(stop, F::IDENTITY))?;
        }
        drop(lineage);
        for candidate in candidates {
            let (_, installed) = self
                .installed_producers
                .select_exact::<F>(candidate.binding)?;
            let origin_matches = prior.is_some()
                || (installed.declaration.ownership
                    == worth_foundational::facade::ProducerPublicationOwnership::Independent
                    && candidate.required_publication.is_none());
            if !origin_matches
                || !source_identity_matches(
                    &candidate,
                    source.runtime_source_identity(),
                    crate::domain_computation::primary_graph::application_query::WorthQueryCheckpointSourceIdentity::new(source.checkpoint_identity()),
                )
                || !implementation_matches::<S, F>(self, &candidate)?
            {
                continue;
            }
            let (_, installed) = self
                .installed_producers
                .select_exact::<F>(candidate.binding)?;
            let original_ready = candidate.original_ready_key.as_ref().is_some_and(|key| {
                key.family_identity() == F::IDENTITY
                    && key.producer_identity() == installed.declaration.identity
                    && self.outputs.output_demands.has_executed_ready(
                        key,
                        scope,
                        observation.lifecycle_incarnation(),
                        candidate.correspondence.as_ref(),
                        &candidate.idempotency_key_identity,
                        &candidate.settlement_identity,
                    )
            });
            if !original_ready
                && !exact_source_contract(&candidate, installed)
                && candidate
                    .completed_coupled_receipt(
                        source.runtime_source_identity(),
                        crate::domain_computation::primary_graph::application_query::WorthQueryCheckpointSourceIdentity::new(source.checkpoint_identity()),
                    )
                    .is_none()
            {
                continue;
            }
            let Some(facts) = expectations::retain(&candidate, execution, request, F::IDENTITY)?
            else {
                continue;
            };
            if qualification::holds(
                self,
                execution,
                before,
                pin,
                &candidate,
                &facts,
                F::IDENTITY,
            )? {
                return Ok(Some(VerifiedAppliedParent {
                    publication: prior.cloned(),
                    source: source.root(),
                    partition: source.partition(),
                    family: F::IDENTITY,
                    pin: pin.clone(),
                    facts,
                    read: None,
                }));
            }
        }
        Ok(None)
    }
}
