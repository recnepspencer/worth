use std::sync::Arc;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_query::facade::ports::ConditionalRuntimeInstallationDenialInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_runtime_bridge::facade::BridgeConditionalExecutionView;

use worth_query_installation::facade::{
    WorthQueryHostConditionalPredicateProvider, WorthQueryInstalledTemporalConditionalOperation,
    WorthQueryNamedClock, WorthQueryNamedClockSource, WorthQueryTemporalIntentProjector,
};
use worth_runtime_bridge::facade::{
    BridgeManagedClockObservationParts, BridgeSealedRuntimeAssembly,
};

use super::super::clock_observation::ErasedClockObservationOutcome;
use super::super::installation::ConditionalClockLease;
use super::super::signal_decision_reentry::WorthQueryConditionalTruthBasis;
use super::{
    authoritative_clock_progression, bridge_clock_outcome, due_wake_retention,
    isolate_clock_source, resource_observation, runtime_rebinding, touch_scope,
    WorthQueryConditionalRetainedResourceCounts, WorthQueryInstalledConditionalOperation,
    WorthQueryInstalledTemporalOperation, WorthQueryPreparedConditionalRuntimeBinding,
};
#[rustfmt::skip]
impl<
        Schema, ApplicationOperation, Input, D, O, F, Node, Provider, Clock, Source, Query, Parameters, QueryResult, Scope, Projector,
        PrincipalBinding, PrincipalMapping, Principal, PrincipalIdentity, PrincipalIdentityBinding, ScopeField, ScopeValue, PrincipalSource,
        QueryAuthorization, Invoker, IntentEntity, IdentityField, IdentityValue, RevisionField,
        RevisionValue, LifecycleField, LifecycleValue, Authorization, DueField,
    > WorthQueryInstalledConditionalOperation<Schema>
    for WorthQueryInstalledTemporalOperation<
        WorthQueryInstalledTemporalConditionalOperation<
            Schema, ApplicationOperation, Input, D, O, F, Node, Provider,
            Clock, Source, Query, Parameters, QueryResult, Scope, Projector,
        >,
        super::super::reconstruction_authority::WorthQueryTemporalReconstructionAccess<
            Schema, PrincipalBinding, PrincipalMapping, Principal, PrincipalIdentity, PrincipalIdentityBinding, Scope,
            ScopeField, ScopeValue, PrincipalSource, QueryAuthorization,
        >,
        super::super::operation_invocation::WorthQueryTemporalOperationExecution<
            Schema, ApplicationOperation, Input, Scope, Invoker, IntentEntity,
            IdentityField, IdentityValue, RevisionField, RevisionValue, LifecycleField, LifecycleValue, Authorization, DueField,
        >,
        Clock,
        Input,
    >
where
    Schema: worth_query_installation::facade::ApplicationSchema + 'static,
    ApplicationOperation: 'static,
    Input: Clone + Send + Sync + 'static,
    D: 'static,
    O: 'static,
    F: 'static,
    Node: 'static,
    Provider: WorthQueryHostConditionalPredicateProvider<Node>,
    Clock: WorthQueryNamedClock,
    Source: WorthQueryNamedClockSource<Clock>,
    Query: 'static,
    Parameters: 'static,
    QueryResult: crate::domain_computation::primary_graph::WorthQueryApplicationProjection<Schema, Query> + 'static,
    Scope: 'static,
    Projector: WorthQueryTemporalIntentProjector<Node, Clock, QueryResult, Input>,
    PrincipalBinding: 'static,
    PrincipalMapping: 'static,
    Principal: 'static,
    PrincipalIdentity: 'static,
    PrincipalIdentityBinding: worth_query_installation::facade::ApplicationIdentityScalarValueBinding<Value = PrincipalIdentity> + 'static,
    ScopeField: worth_query_declaration::facade::application_schema::fragment::RecordSelection<Entity = Scope, Value = ScopeValue>,
    ScopeField::Binding: worth_query_installation::facade::ApplicationScalarValueBinding<Value = ScopeValue>,
    ScopeValue: Clone + Send + Sync + 'static,
    PrincipalSource: super::super::reconstruction_authority::WorthQueryTemporalPrincipalSource<Schema>,
    QueryAuthorization: super::super::WorthQueryTemporalQueryAuthorization<Schema, Query, Parameters, QueryResult, Principal, PrincipalIdentity, Scope>,
    Invoker: super::super::operation_invocation::WorthQueryTemporalOperationInvoker<Schema, ApplicationOperation, Input, Scope>,
    IntentEntity: 'static,
    IdentityField: worth_query_declaration::facade::application_schema::fragment::RecordSelection<Entity = IntentEntity, Value = IdentityValue>,
    IdentityField::Binding: worth_query_installation::facade::ApplicationReadableScalarValueBinding<Value = IdentityValue>,
    IdentityValue: Clone + Send + 'static,
    RevisionField: worth_query_declaration::facade::application_schema::fragment::RecordSelection<Entity = IntentEntity, Value = RevisionValue>,
    RevisionField::Binding: worth_query_installation::facade::ApplicationReadableScalarValueBinding<Value = RevisionValue> + worth_query_installation::facade::WorthQueryTemporalIntentRevisionValue,
    RevisionValue: Clone + Send + 'static,
    LifecycleField: worth_query_declaration::facade::application_schema::fragment::RecordSelection<Entity = IntentEntity, Value = LifecycleValue>,
    LifecycleField::Binding: worth_query_installation::facade::ApplicationReadableScalarValueBinding<Value = LifecycleValue>,
    LifecycleValue: Clone + Send + Sync + 'static,
    Authorization: super::super::WorthQueryTemporalOperationAuthorization<Schema, ApplicationOperation, Input, Scope> + 'static,
    RevisionField::WriteMarker: worth_query_declaration::facade::application_schema::OperationWrites<ApplicationOperation>,
    LifecycleField::WriteMarker: worth_query_declaration::facade::application_schema::OperationWrites<ApplicationOperation>,
    DueField: super::super::operation_invocation::WorthQueryTemporalDueFieldWriter<Schema, IntentEntity, ApplicationOperation>,
{
    fn handoff_to_home(
        &mut self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        bridge: &crate::domain_computation::primary_graph::managed_bridge::conditional_execution::ConditionalExecutionOwner<'_>,
    ) -> Result<(), crate::domain_computation::primary_graph::WorthQueryHomeRetirementDenial> {
        self.handoff_to_home(request, runtime, bridge)
    }

    fn reset_retained_wakes_for_replay_for_test(&mut self) {
        due_wake_retention::reset_retained_wakes_for_replay_for_test(&mut self.retained_wakes, &mut self.operation_totals);
    }

    fn reenter_retained_wakes_continuation_for_test(
        &mut self, phase: &WorthQueryAdvancementPhase<'_>, bridge: &BridgeConditionalExecutionView<'_>,
        runtime: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>, truth: &WorthQueryConditionalTruthBasis,
    ) -> ErasedClockObservationOutcome {
        let execution = match execution_request_for(phase, runtime.inner.runtime.product_runtime_ref()) {
            Ok(execution) => execution,
            Err(cause) => return ErasedClockObservationOutcome::Failed { kind: super::WorthQueryConditionalClockObservationFailureKind::ExecutionRequest(cause.into()), detail: "foreign conditional advancement phase".to_string() },
        };
        let managed_clock = self.managed_clock.as_ref().expect("selected conditional operation retains a managed clock");
        let operation = self.definition.binding.clocked_node().provider().node().operation().application_operation();
        match super::super::application_operation_reentry::reenter_retained_wakes(&execution, phase, runtime, truth.product(), bridge, managed_clock, operation, &self.definition.reconstruction, &self.definition.execution, &mut self.reconstructed_intents, &mut self.retained_wakes, &self.runtime_canonical_identity, 0) {
            Ok(counts) => ErasedClockObservationOutcome::Accepted(due_wake_retention::complete_continuation_receipt_for_test(counts, &mut self.retained_wakes, &mut self.operation_totals)),
            Err(cause) => ErasedClockObservationOutcome::Failed { detail: String::from("conditional continuation publication refused"), kind: super::WorthQueryConditionalClockObservationFailureKind::Obligation(cause) },
        }
    }
    fn binding_identity(&self) -> &str {
        self.definition.binding_identity.support_identity()
    }

    fn pending_managed_cleanup(&self) -> Option<crate::domain_computation::WorthQueryMutationCleanupFailureKind> {
        super::super::retained_managed_cleanup::pending_kind(self.retained_wakes.iter()
            .chain(self.inactive_bindings.values().flat_map(|binding| binding.retained_wakes.iter())))
    }

    fn take_released_managed_cleanup(&mut self) -> Option<crate::domain_computation::primary_graph::WorthQueryApplicationManagedCleanupReceipt> {
        super::super::retained_managed_cleanup::take_released_original(self.retained_wakes.iter_mut()
            .chain(self.inactive_bindings.values_mut().flat_map(|binding| binding.retained_wakes.iter_mut())))
    }

    fn installation_canonical_work(
        &self,
    ) -> worth_query_installation::facade::WorthQueryCanonicalWorkEvidence {
        self.definition.installation_canonical_work
    }

    fn clock_lease(&self) -> Arc<ConditionalClockLease> {
        Arc::clone(&self.definition.clock_lease)
    }

    fn admit_operation_binding(&self, view: &BridgeConditionalExecutionView<'_>, basis: &worth_signal::facade::branch::AdmittedSignalBranchBasis) -> Result<(worth_runtime_bridge::facade::BridgeConditionalSignalBasisBinding, bool), worth_runtime_bridge::facade::BridgeConditionalDenial> {
        self.bootstrap_route.admit_view_signal_basis(view, basis).map(|binding| (binding, self.bootstrap_route.is_authored()))
    }
    fn admit_authored_route(&mut self, fresh: &worth_runtime_bridge::facade::BridgeFreshAuthoredBindings) -> Result<(), worth_runtime_bridge::facade::BridgeAuthoredReadmissionDenial> {
        self.bootstrap_route.admit_authored_declaration(fresh)
    }
    fn selected_clock(&self, basis: &crate::basis::WorthQueryProductBranchReadIdentity) -> Option<&worth_runtime_bridge::facade::BridgeManagedClockBinding> {
        self.active_affinity.as_ref().filter(|affinity| affinity.identity() == basis)?;
        self.managed_clock.as_ref()
    }
    fn selected_lowering(&self) -> Option<Arc<worth_runtime_bridge::facade::BridgeInstalledConditionalLowering>> {
        self.active_lowering().map(Arc::clone)
    }

    fn retain_direct_delivery(
        &mut self,
        receipt: &worth_runtime_bridge::facade::BridgeCorrespondenceDeliveryReceipt,
    ) {
        self.pending_invalidations.retain_direct(receipt)
    }

    fn select_product_binding(
        &mut self,
execution: &worth_execution::ExecutionRequest<'_, '_>,
        bridge: &BridgeConditionalExecutionView<'_>,
        runtime: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        truth: &WorthQueryConditionalTruthBasis,
    ) -> Result<(), super::super::installation::WorthQueryConditionalRuntimeInstallationDenial> {
        self.select_product_evaluation_binding(execution, bridge, runtime, truth)
    }

    fn reconstruct(
        &mut self,
        _runtime: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    ) -> Result<(), super::super::installation::WorthQueryConditionalRuntimeInstallationDenial> {
        Ok(())
    }

    #[rustfmt::skip]
    fn reconcile_reconstruction(&mut self, bridge: &mut BridgeSealedRuntimeAssembly) -> Result<(), super::super::installation::WorthQueryConditionalRuntimeInstallationDenial> {
        let Some(managed_clock) = self.managed_clock.as_ref() else { return Ok(()); };
        super::super::temporal_reconstruction::reconcile_temporal_intents(&bridge.conditional_execution_view(), managed_clock, &mut self.reconstructed_intents)
    }

    fn prepare_derived_runtime_reinstallation(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        bridge: &mut worth_runtime_bridge::facade::BridgePreparedConditionalReconstitution,
        product: &crate::basis::WorthQueryProductBranchLease,
    ) -> Result<
        WorthQueryPreparedConditionalRuntimeBinding,
        super::super::installation::WorthQueryConditionalRuntimeInstallationDenial,
    > {
        super::super::retained_managed_cleanup::admit_reinstallation(
            self.pending_managed_cleanup(), self.definition.binding_identity.support_identity())?;
        let mut prepared = runtime_rebinding::prepare_temporal_runtime_binding(
            &self.definition.binding,
            bridge,
            self.active_lowering().ok_or_else(|| super::super::installation::WorthQueryConditionalRuntimeInstallationDenial::from_kind_and_subject(
                super::super::installation::WorthQueryConditionalRuntimeInstallationDenialKind::ApplicationHomeOwnsLifecycle,
                "authored temporal reinstallation requires its Home lifecycle"))?,
            Arc::clone(&self.runtime_binding_identity),
            product,
        )?;
        prepared.authoritative_commit_cursor = super::super::authoritative_reconsideration::current_installation_cursor(runtime)?;
        let reconstruction = super::super::temporal_reconstruction::reconstruct_temporal_intents(execution,
            runtime, &self.definition.binding, &self.definition.reconstruction, self.definition.execution.identity_field,
            product,
        )?;
        prepared.reconstructed_intent_count = reconstruction.intents.len();
        prepared.commit_watch = touch_scope::successor(
            execution,
            None,
            &reconstruction.intents,
            prepared.lowering.as_ref(),
            Some(reconstruction.intents.len()),
        )?;
        prepared.authoritative_reconstruction = Box::new(reconstruction);
        Ok(prepared)
    }

    fn apply_derived_runtime_reinstallation(
        &mut self,
        prepared: WorthQueryPreparedConditionalRuntimeBinding,
    ) -> Result<(), super::super::installation::WorthQueryConditionalRuntimeInstallationDenial> {
        runtime_rebinding::apply_temporal_runtime_binding(self, prepared)
    }

    #[rustfmt::skip]
    fn reconcile_prepared_runtime_reinstallation(&self, bridge: &mut worth_runtime_bridge::facade::BridgePreparedConditionalReconstitution, prepared: &mut WorthQueryPreparedConditionalRuntimeBinding) -> Result<(), super::super::installation::WorthQueryConditionalRuntimeInstallationDenial> {
        let reconstruction = prepared.authoritative_reconstruction.downcast_mut::<super::super::temporal_reconstruction::WorthQueryTemporalReconstruction<Clock, Input>>().ok_or_else(runtime_rebinding::foreign_reconstruction)?;
        super::super::temporal_reconstruction::reconcile_prepared_temporal_intents(bridge, &prepared.managed_clock, &mut reconstruction.intents)
    }

    fn observe_clock(
        &mut self,
        caller_execution: &worth_execution::ExecutionRequest<'_, '_>,
        phase: &WorthQueryAdvancementPhase<'_>,
        bridge: &BridgeConditionalExecutionView<'_>,
        runtime: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        truth: &WorthQueryConditionalTruthBasis,
    ) -> ErasedClockObservationOutcome {
        let phase_exec = match self.prepare_observe_execution(caller_execution, phase, bridge, runtime) {
            Ok(exec) => exec,
            Err(outcome) => return outcome,
        };
        super::super::retained_managed_cleanup::retry_wakes(self.retained_wakes.iter_mut()
            .chain(self.inactive_bindings.values_mut().flat_map(|binding| binding.retained_wakes.iter_mut())), phase);
        let observation = match isolate_clock_source(|| self.definition.binding.observe_clock_for_runtime()) {
            Ok(observation) => observation,
            Err(outcome) => return outcome,
        };
        let coordinate = observation.observed_time().nanoseconds();
        let managed_clock = self.managed_clock.as_ref().expect("selected operation retains its clock");
        let clock_observation = BridgeManagedClockObservationParts {
            binding: managed_clock,
            source_identity: observation.source().as_str(),
            timeline_identity: observation.timeline().as_str(),
            sequence: observation.sequence(),
            observed_coordinate: coordinate,
        };
        match bridge.managed_input_observation_stop(&clock_observation) {
            Ok(None) => {}
            outcome => return bridge_clock_outcome::map_bridge_clock_outcome(outcome.map(Option::unwrap), |_| unreachable!()),
        }
        self.pending_invalidations.carry_owed();
        let authoritative = {
            let Some(affinity) = self.active_affinity.as_ref() else {
                return authoritative_clock_progression::runtime_rejection(
                    "conditional clock observation requires a selected product binding"
                        .to_string(),
                );
            };
            let interest = self.commit_watch.interest(self.bootstrap_commit_catch_up_pending);
            match authoritative_clock_progression::reconsider_authoritative_clock_work(phase,
                authoritative_clock_progression::AuthoritativeClockWork {
                    runtime,
                    bridge,
                    signal_basis: affinity.signal_basis(),
                    clock_observation: &clock_observation,
                    relational_branch: truth.product().relational_basis_descriptor().branch_id(),
                    relational_commit_ceiling: affinity.relational_commit_ceiling(),
                    cursor: &mut self.authoritative_commit_cursor,
                    maximum_commits: self.definition.binding.bounds().maximum_due_wakes_per_observation(),
                    interest,
                    pending: &mut self.pending_invalidations,
                    retained_wakes: &mut self.retained_wakes,
                    runtime_binding_identity: &self.runtime_binding_identity,
                    runtime_capability_identity: self.runtime_capability_identity,
                    truth,
                },
            ) {
                Ok(progress) => progress,
                Err(authoritative_clock_progression::AuthoritativeClockStop::Failed(outcome)) => return outcome,
            }
        };
        let signal_basis = self.active_affinity.as_ref()
            .expect("progressed operation retains its selected binding").signal_basis();
        self.retained_wakes.retain(|wake| {
            wake.continuation_identity.is_some() || !bridge.managed_due_wake_was_rearmed(managed_clock, &wake.due)
        });
        if !authoritative.work_remaining {
            super::super::authoritative_reconsideration::reconsider_retained_wakes_for_deliveries(
                phase,
                bridge,
                self.pending_invalidations.direct(),
                &mut self.retained_wakes,
                signal_basis,
                &self.runtime_binding_identity,
                self.runtime_capability_identity,
                truth,
            );
            self.pending_invalidations.owe_direct();
        }
        if authoritative.caught_up_to_latest {
            self.bootstrap_commit_catch_up_pending = false;
        }
        let defer_reentry = authoritative.work_remaining
            && bridge.managed_clock_has_event_driven_wakes(managed_clock).unwrap_or(true);
        let outcome = bridge.observe_managed_clock(clock_observation);
        let mut persistence_denial = None;
        let retain_and_reenter = |accepted| {
            let mut released = self.pending_invalidations.release();
            let receipt = due_wake_retention::retain_due(
                phase, accepted, bridge, truth, &released.deliveries, signal_basis,
                &self.runtime_binding_identity, self.runtime_capability_identity,
                &mut self.retained_wakes,
            );
            let operation = self.definition.binding.clocked_node().provider().node().operation().application_operation();
            let reentry = (!defer_reentry).then(|| super::super::application_operation_reentry::reenter_retained_wakes(
                &phase_exec, phase, runtime, truth.product(), bridge, managed_clock, operation,
                &self.definition.reconstruction, &self.definition.execution,
                &mut self.reconstructed_intents, &mut self.retained_wakes,
                &self.runtime_canonical_identity, coordinate,
            )).transpose();
            let counts = match reentry {
                Ok(counts) => counts.unwrap_or_default(),
                Err(cause) => {
                    self.pending_invalidations.restore_released(released);
                    persistence_denial = Some(cause);
                    return receipt;
                }
            };
            released.deliveries =
                super::super::authoritative_reconsideration::promote_performed_signal_deliveries(
                    std::mem::take(&mut released.deliveries),
                    &mut self.retained_wakes,
                );
            let mut receipt = due_wake_retention::complete_clock_receipt(
                receipt, counts, authoritative, released,
                &mut self.retained_wakes, &mut self.operation_totals,
            );
            super::super::retained_managed_cleanup::include_retained_cleanup(&mut receipt,
                self.inactive_bindings.values().flat_map(|binding| binding.retained_wakes.iter()));
            receipt
        };
        let outcome = bridge_clock_outcome::map_bridge_clock_outcome(outcome, retain_and_reenter);
        match persistence_denial {
            Some(cause) => ErasedClockObservationOutcome::Failed {
                detail: String::from("conditional continuation publication refused"),
                kind: super::WorthQueryConditionalClockObservationFailureKind::Obligation(cause),
            },
            None => outcome,
        }
    }

    fn settle_resolved_continuation(
        &mut self,
        key: [u8; 32],
        intent: [u8; 32],
        finish_confirmed: bool,
        bridge: Option<&BridgeConditionalExecutionView<'_>>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) {
        self.settle_resolved_continuation_wakes(key, intent, finish_confirmed, bridge, execution);
    }

    fn retained_resource_counts(&self) -> WorthQueryConditionalRetainedResourceCounts {
        resource_observation::retained_resource_counts(self)
    }
    fn reconstruction_work(&self) -> super::super::temporal_reconstruction::WorthQueryTemporalReconstructionWork {
        self.reconstruction_work
    }
    fn lifecycle_resources(&self) -> super::super::lifecycle_inventory::WorthQueryConditionalOperationLiveness {
        resource_observation::lifecycle_resources(self)
    }
    fn temporal_original_key(
        &self, product: &crate::basis::WorthQueryProductBranchLease, intent_identity: &str,
        revision: u64, host_idempotency: &str, input_identity: &str,
    ) -> Option<Result<([u8; 32], [u8; 32]), worth_foundational::facade::CanonicalDigestDerivationDenial>> {
        Some(super::super::application_operation_reentry::temporal_idempotency::derive_for_product(
            &self.runtime_canonical_identity, product, intent_identity, revision, host_idempotency, input_identity,
        ))
    }
}
