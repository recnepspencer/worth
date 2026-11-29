use super::evaluation_predecessor::WorthQueryPredecessorEvaluationState;
use std::{collections::BTreeMap, sync::Arc};
use worth_query_execution_query::facade::ports::ConditionalRuntimeInstallationDenialInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_runtime_bridge::facade::BridgeConditionalExecutionView;

use worth_query_installation::facade::{
    WorthQueryHostConditionalPredicateProvider, WorthQueryInstalledTemporalConditionalOperation,
    WorthQueryNamedClock, WorthQueryNamedClockSource, WorthQueryTemporalIntentProjector,
};
use worth_runtime_bridge::facade::{
    BridgeConditionalSignalBasisBinding, BridgeInstalledConditionalLowering,
    BridgeManagedClockBinding,
};

use super::super::{
    signal_decision_reentry::WorthQueryRetainedConditionalWake,
    temporal_reconstruction::{
        WorthQueryReconstructedTemporalIntent, WorthQueryTemporalReconstructionWork,
    },
};

pub(in crate::domain_computation::primary_graph::conditional_operation) struct WorthQueryInactiveTemporalEvaluationBinding<
    Clock,
    Input,
> {
    pub(super) affinity: super::evaluation_affinity::WorthQueryConditionalEvaluationAffinity,
    pub(super) managed_clock: BridgeManagedClockBinding,
    pub(super) retained_wakes: Vec<WorthQueryRetainedConditionalWake>,
    pub(super) pending_invalidations:
        worth_runtime_bridge::facade::BridgePendingGranularInvalidations,
    pub(super) reconstructed_intents:
        BTreeMap<String, WorthQueryReconstructedTemporalIntent<Clock, Input>>,
    pub(super) reconstruction_work: WorthQueryTemporalReconstructionWork,
    pub(super) authoritative_commit_cursor:
        Option<worth_relational::facade::publication::PatchStreamPosition>,
    pub(super) commit_watch: worth_runtime_bridge::facade::BridgeRetainedTouchScope,
}

#[rustfmt::skip]
impl<
        Schema, ApplicationOperation, Input, D, O, F, Node, Provider, Clock, Source, Query, Parameters, QueryResult, Scope, Projector,
        PrincipalBinding, PrincipalMapping, Principal, PrincipalIdentity, PrincipalIdentityBinding, ScopeField, ScopeValue, PrincipalSource,
        QueryAuthorization, Invoker, IntentEntity, IdentityField, IdentityValue, RevisionField,
        RevisionValue, LifecycleField, LifecycleValue, Authorization, DueField,
    > super::WorthQueryInstalledTemporalOperation<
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
{
    pub(super) fn select_product_evaluation_binding(
        &mut self,
execution: &worth_execution::ExecutionRequest<'_, '_>,
        bridge: &BridgeConditionalExecutionView<'_>,
        runtime: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        truth: &super::super::signal_decision_reentry::WorthQueryConditionalTruthBasis,
    ) -> Result<(), super::super::installation::WorthQueryConditionalRuntimeInstallationDenial> {
        let selected_identity = crate::basis::WorthQueryProductBranchReadIdentity::from_observation(
            truth.product().observation(),
        );
        if self
            .active_affinity
            .as_ref()
            .is_some_and(|active| active.identity() == &selected_identity)
        {
            return Ok(());
        }
        let active_identity = self
            .active_affinity
            .as_ref()
            .map(|active| active.identity().position().clone());
        if let Some(mut selected) = self.inactive_bindings.remove(selected_identity.position()) {
            if let Some(active_identity) = active_identity {
                self.swap_evaluation_binding(&mut selected);
                self.inactive_bindings.insert(active_identity, selected);
            } else {
                self.activate_first_evaluation_binding(selected);
            }
            return Ok(());
        }

        let predecessor = self.predecessor_binding_state(&selected_identity, truth.signal_basis());
        let mut selected = self.fresh_evaluation_binding(execution, bridge, runtime, truth, predecessor.as_ref())?;
        if let Some(pred) = &predecessor
            && pred.same_branch
        {
            match &pred.source {
                super::evaluation_predecessor::PredecessorBindingSource::Active => {
                    selected
                        .pending_invalidations
                        .absorb_predecessor(&mut self.pending_invalidations);
                }
                super::evaluation_predecessor::PredecessorBindingSource::Inactive(position) => {
                    if let Some(binding) = self.inactive_bindings.get_mut(position) {
                        selected
                            .pending_invalidations
                            .absorb_predecessor(&mut binding.pending_invalidations);
                    }
                }
            }
        }
        if let Some(active_identity) = active_identity {
            let superseded_on_same_branch = self.active_affinity.as_ref().is_some_and(|active| {
                active.is_predecessor_of(&selected_identity)
                    && active.signal_basis().signal_basis().branch_id()
                        == truth.signal_basis().branch_id()
            });
            self.swap_evaluation_binding(&mut selected);
            let can_reclaim = superseded_on_same_branch
                && !selected.pending_invalidations.has_owed()
                && super::predecessor_custody::wakes_disposable_metered(
                    execution,
                    &selected.retained_wakes,
                );
            if can_reclaim && bridge.close_managed_clock(&selected.managed_clock).is_ok() {
                // Predecessor closed and reclaimed with zero live continuations or owed deliveries.
            } else {
                self.inactive_bindings.insert(active_identity, selected);
            }
        } else {
            self.activate_first_evaluation_binding(selected);
        }
        Ok(())
    }

    fn fresh_evaluation_binding(
        &mut self,
execution: &worth_execution::ExecutionRequest<'_, '_>,
        bridge: &BridgeConditionalExecutionView<'_>,
        runtime: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        truth: &super::super::signal_decision_reentry::WorthQueryConditionalTruthBasis,
        predecessor: Option<&WorthQueryPredecessorEvaluationState>,
    ) -> Result<WorthQueryInactiveTemporalEvaluationBinding<Clock, Input>, super::super::installation::WorthQueryConditionalRuntimeInstallationDenial> {
        let exact = self.bootstrap_route
            .admit_view_signal_basis(bridge, truth.signal_basis())
            .map_err(|denial| {
                super::super::installation::WorthQueryConditionalRuntimeInstallationDenial::from_kind_and_subject(
                    super::super::installation::WorthQueryConditionalRuntimeInstallationDenialKind::BridgeConditional(Box::new(denial.kind())),
                    format!("{:?}: {}", denial.kind(), denial.detail()),
                )
            })?;
        let lowering = exact.installed_lowering();
        self.create_evaluation_binding(execution, bridge, runtime, truth, exact, &lowering, predecessor)
    }

    fn create_evaluation_binding(
        &mut self,
execution: &worth_execution::ExecutionRequest<'_, '_>,
        bridge: &BridgeConditionalExecutionView<'_>,
        runtime: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        truth: &super::super::signal_decision_reentry::WorthQueryConditionalTruthBasis,
        exact: BridgeConditionalSignalBasisBinding,
        lowering: &Arc<BridgeInstalledConditionalLowering>,
        predecessor: Option<&WorthQueryPredecessorEvaluationState>,
    ) -> Result<WorthQueryInactiveTemporalEvaluationBinding<Clock, Input>, super::super::installation::WorthQueryConditionalRuntimeInstallationDenial> {
        let evaluation_ordinal = self.next_evaluation_binding_ordinal;
        self.next_evaluation_binding_ordinal = evaluation_ordinal.checked_add(1).ok_or_else(|| {
            super::super::installation::WorthQueryConditionalRuntimeInstallationDenial::from_kind_and_subject(
                super::super::installation::WorthQueryConditionalRuntimeInstallationDenialKind::RetentionIdentityExhausted,
                "conditional evaluation binding identity space is exhausted",
            )
        })?;
        let clock = self.definition.binding.clocked_node();
        let bounds = self.definition.binding.bounds();
        let reconstruction = super::super::temporal_reconstruction::reconstruct_temporal_intents(execution,
            runtime,
            &self.definition.binding,
            &self.definition.reconstruction,
            self.definition.execution.identity_field,
            truth.product(),
        )?;
        let mut intents = reconstruction.intents;
        let maximum_watch_records = bridge
            .conditional_evaluation_budget()
            .maximum_retained_slots
            .map(|slots| slots.checked_mul(bounds.maximum_reconstruction_rows()).ok_or_else(|| {
                super::super::installation::WorthQueryConditionalRuntimeInstallationDenial::from_kind_and_subject(
                    super::super::installation::WorthQueryConditionalRuntimeInstallationDenialKind::RetentionCapacityExhausted,
                    "conditional commit watch capacity overflowed")
            })).transpose()?;
        let commit_watch = super::touch_scope::successor(
            execution,
            predecessor.map(|state| &state.commit_watch),
            &intents,
            lowering,
            maximum_watch_records,
        )?;
        let managed_clock = bridge
            .install_managed_clock(worth_runtime_bridge::facade::BridgeManagedClockInstallationParts {
                lowering,
                binding_identity: Arc::from(format!("{}:evaluation={evaluation_ordinal}", self.runtime_binding_identity)),
                source_identity: Arc::from(clock.source_identity().as_str()),
                timeline_identity: Arc::from(clock.timeline_identity().as_str()),
                maximum_active_intents: bounds.maximum_reconstruction_rows(),
                maximum_due_wakes_per_observation: bounds.maximum_due_wakes_per_observation(),
            })
            .map_err(|denial| {
                super::super::installation::WorthQueryConditionalRuntimeInstallationDenial::from_kind_and_subject(
                    super::super::installation::WorthQueryConditionalRuntimeInstallationDenialKind::ManagedTemporal(denial.kind()),
                    denial.detail(),
                )
            })?;
        let mut reconcile = || {
            super::super::temporal_reconstruction::reconcile_temporal_intents(
                bridge, &managed_clock, &mut intents,
            )?;
            use super::evaluation_predecessor::PredecessorBindingSource;
            if let Some(predecessor) = predecessor.filter(|state| state.same_branch) {
                let previous = match &predecessor.source {
                    PredecessorBindingSource::Active => self
                        .managed_clock
                        .as_ref()
                        .map(|clock| (clock, &self.retained_wakes)),
                    PredecessorBindingSource::Inactive(position) => self
                        .inactive_bindings
                        .get(position)
                        .map(|binding| (&binding.managed_clock, &binding.retained_wakes)),
                };
                if let Some((clock, wakes)) = previous {
                    let unsettled = wakes
                        .iter()
                        .filter_map(WorthQueryRetainedConditionalWake::awaiting_reentry);
                    bridge.inherit_managed_input_changes(*execution, clock, &managed_clock, unsettled)
                        .map_err(|denial| super::super::temporal_reconstruction::bridge_reconstruction_denial(denial.detail()))?;
                }
            }
            Ok(())
        };
        if let Err(denial) = reconcile() {
            let _ = bridge.close_managed_clock(&managed_clock);
            return Err(denial);
        }
        Ok(WorthQueryInactiveTemporalEvaluationBinding {
            affinity: super::evaluation_affinity::WorthQueryConditionalEvaluationAffinity::new(
                truth.product(),
                exact,
            ),
            managed_clock,
            retained_wakes: Vec::new(),
            pending_invalidations: worth_runtime_bridge::facade::BridgePendingGranularInvalidations::empty(),
            reconstructed_intents: intents,
            reconstruction_work: reconstruction.work,
            authoritative_commit_cursor: predecessor
                .map(|state| state.cursor)
                .unwrap_or(self.authoritative_commit_cursor),
            commit_watch,
        })
    }

    fn predecessor_binding_state(
        &self,
        selected: &crate::basis::WorthQueryProductBranchReadIdentity,
        selected_signal_basis: &worth_signal::facade::branch::AdmittedSignalBranchBasis,
    ) -> Option<WorthQueryPredecessorEvaluationState> {
        super::evaluation_predecessor::select(
            self.active_affinity.as_ref(), self.authoritative_commit_cursor,
            &self.commit_watch, &self.inactive_bindings, selected, selected_signal_basis,
        )
    }
}

impl<Binding, Reconstruction, Execution, Clock, Input>
    super::WorthQueryInstalledTemporalOperation<Binding, Reconstruction, Execution, Clock, Input>
{
    pub(super) fn active_lowering(&self) -> Option<&Arc<BridgeInstalledConditionalLowering>> {
        self.active_affinity
            .as_ref()
            .map(|affinity| affinity.signal_basis().installed_lowering_ref())
            .or_else(|| self.bootstrap_route.memory_anchor())
    }

    pub(super) fn swap_evaluation_binding(
        &mut self,
        binding: &mut WorthQueryInactiveTemporalEvaluationBinding<Clock, Input>,
    ) {
        let active = self
            .active_affinity
            .as_mut()
            .expect("only a selected evaluation binding can be cached");
        std::mem::swap(active, &mut binding.affinity);
        std::mem::swap(
            self.managed_clock
                .as_mut()
                .expect("selected evaluation binding retains a managed clock"),
            &mut binding.managed_clock,
        );
        std::mem::swap(&mut self.retained_wakes, &mut binding.retained_wakes);
        std::mem::swap(
            &mut self.pending_invalidations,
            &mut binding.pending_invalidations,
        );
        std::mem::swap(
            &mut self.reconstructed_intents,
            &mut binding.reconstructed_intents,
        );
        std::mem::swap(
            &mut self.reconstruction_work,
            &mut binding.reconstruction_work,
        );
        std::mem::swap(
            &mut self.authoritative_commit_cursor,
            &mut binding.authoritative_commit_cursor,
        );
        std::mem::swap(&mut self.commit_watch, &mut binding.commit_watch);
    }

    pub(super) fn activate_first_evaluation_binding(
        &mut self,
        binding: WorthQueryInactiveTemporalEvaluationBinding<Clock, Input>,
    ) {
        let WorthQueryInactiveTemporalEvaluationBinding {
            affinity,
            managed_clock,
            mut retained_wakes,
            pending_invalidations,
            reconstructed_intents,
            reconstruction_work,
            authoritative_commit_cursor,
            commit_watch,
        } = binding;
        self.active_affinity = Some(affinity);
        self.managed_clock = Some(managed_clock);
        let mut preserved = std::mem::take(&mut self.retained_wakes);
        super::super::retained_managed_cleanup::retain_cleanup_wakes(&mut preserved);
        preserved.append(&mut retained_wakes);
        self.retained_wakes = preserved;
        self.pending_invalidations = pending_invalidations;
        self.reconstructed_intents = reconstructed_intents;
        self.reconstruction_work = reconstruction_work;
        self.authoritative_commit_cursor = authoritative_commit_cursor;
        self.commit_watch = commit_watch;
    }
}
