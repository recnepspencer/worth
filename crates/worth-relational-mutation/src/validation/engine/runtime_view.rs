use crate::branch_port::runtime::state::subsystems::services::instrumentation::RuntimeInstrumentation;
use crate::contracts::identity::data::primitives::KindId;
use crate::runtime::state::subsystems::schema_contract_runtime::SchemaContractRuntimeSubsystem;

/// The configuration and immutable read handles selected by the owner.
pub struct InvariantRuntimeInputs<'a> {
    pub selected_registry: crate::branch_port::schema::registry_custody::SchemaRegistryCustody,
    pub prior_registry: Option<crate::branch_port::schema::registry_custody::SchemaRegistryCustody>,
    pub commit_work_budget: Option<crate::contracts::execution::request_work::RequestWorkBudget>,
    pub config:
        std::sync::Arc<crate::contracts::config::data::runtime_config::RelationalRuntimeConfig>,
    pub schema_contract_runtime: std::sync::Arc<SchemaContractRuntimeSubsystem>,
    pub instrumentation: &'a RuntimeInstrumentation,
    #[cfg(test)]
    pub(crate) current_version_id: crate::contracts::identity::data::primitives::VersionId,
    pub entity_count: usize,
    pub relation_count: usize,
    pub version_depth: usize,
    pub snapshot_pressure: bool,
}

/// Read-only validation projection shared by the runtime and preparation port.
///
/// The configuration and the contract runtime lowered from it are held as the
/// one snapshot taken when the view was made, so every question this view
/// answers is answered against the same configuration even if the owner
/// installs a new one meanwhile.
#[derive(Clone)]
pub struct InvariantRuntimeView<'a> {
    pub selected_registry: crate::branch_port::schema::registry_custody::SchemaRegistryCustody,
    pub(crate) prior_registry: Option<crate::branch_port::schema::registry_custody::SchemaRegistryCustody>,
    pub(crate) custom_kernel_posture: worth_foundational::ExecutionPosture,
    pub(crate) commit_work_budget: Option<crate::contracts::execution::request_work::RequestWorkBudget>,
    pub(crate) config: std::sync::Arc<crate::contracts::config::data::runtime_config::RelationalRuntimeConfig>,
    pub(crate) schema_contract_runtime: std::sync::Arc<SchemaContractRuntimeSubsystem>,
    instrumentation: &'a RuntimeInstrumentation,
    counter_sink: Option<
        &'a std::sync::Mutex<
            crate::contracts::performance::data::runtime_complexity_counters::RuntimeComplexityCounters,
        >,
    >,
    shared_candidate_inputs:
        Option<std::sync::Arc<super::input_preparation::SharedCandidateInputs>>,
    #[cfg(test)]
    current_version_id: crate::contracts::identity::data::primitives::VersionId,
    entity_count: usize,
    relation_count: usize,
    version_depth: usize,
    snapshot_pressure: bool,
    unique_field_audit: &'a [(crate::contracts::indexes::data::definition::DerivedIndexId, worth_foundational::facade::AspectValue)],
    incoming_indexes: Option<&'a dyn crate::validation::custom_rule::incoming_aggregate::IncomingAggregateIndexes>,
    incoming_candidate: Option<crate::validation::custom_rule::incoming_aggregate::IncomingAggregateCandidate<'a>>,
    names: Option<&'a dyn crate::validation::custom_rule::CustomInvariantNameSource>,
    admission_time: Option<worth_foundational::facade::CanonicalTimestamp>,
    commit_origin: crate::contracts::runtime::operation_control::RelationalCommitOrigin,
}

impl<'a> InvariantRuntimeView<'a> {
    /// This view with the owner's persistent names for the commit under
    /// evaluation; `None` leaves installed invariants without name reads.
    pub fn with_names<'round>(
        &self,
        names: Option<&'round dyn crate::validation::custom_rule::CustomInvariantNameSource>,
    ) -> InvariantRuntimeView<'round>
    where
        'a: 'round,
    {
        let mut view: InvariantRuntimeView<'round> = self.clone();
        view.names = names;
        view
    }

    /// This view with the caller's trusted admission instant for the commit
    /// under evaluation; `None` leaves installed invariants without one.
    pub fn with_admission_time(
        mut self,
        admitted_at: Option<worth_foundational::facade::CanonicalTimestamp>,
    ) -> Self {
        self.admission_time = admitted_at;
        self
    }

    pub(crate) const fn admission_time(
        &self,
    ) -> Option<worth_foundational::facade::CanonicalTimestamp> {
        self.admission_time
    }

    /// This view with the caller's declared origin for the commit under
    /// evaluation; the default is `Authored`.
    pub fn with_commit_origin(
        mut self,
        origin: crate::contracts::runtime::operation_control::RelationalCommitOrigin,
    ) -> Self {
        self.commit_origin = origin;
        self
    }

    pub(crate) const fn commit_origin(
        &self,
    ) -> crate::contracts::runtime::operation_control::RelationalCommitOrigin {
        self.commit_origin
    }

    pub(crate) fn names(
        &self,
    ) -> Option<&'a dyn crate::validation::custom_rule::CustomInvariantNameSource> {
        self.names
    }

    pub fn from_inputs(inputs: InvariantRuntimeInputs<'a>) -> Self {
        Self {
            selected_registry: inputs.selected_registry,
            prior_registry: inputs.prior_registry,
            custom_kernel_posture: worth_foundational::ExecutionPosture::Serial,
            commit_work_budget: inputs.commit_work_budget,
            config: inputs.config,
            schema_contract_runtime: inputs.schema_contract_runtime,
            instrumentation: inputs.instrumentation,
            counter_sink: None,
            shared_candidate_inputs: None,
            #[cfg(test)]
            current_version_id: inputs.current_version_id,
            entity_count: inputs.entity_count,
            relation_count: inputs.relation_count,
            version_depth: inputs.version_depth,
            snapshot_pressure: inputs.snapshot_pressure,
            unique_field_audit: &[],
            names: None,
            incoming_indexes: None,
            incoming_candidate: None,
            admission_time: None,
            commit_origin:
                crate::contracts::runtime::operation_control::RelationalCommitOrigin::Authored,
        }
    }

    pub fn with_incoming_indexes(
        mut self,
        indexes: &'a dyn crate::validation::custom_rule::incoming_aggregate::IncomingAggregateIndexes,
    ) -> Self {
        self.incoming_indexes = Some(indexes);
        self
    }

    pub(crate) fn with_incoming_candidate<'round>(
        &self,
        candidate: crate::validation::custom_rule::incoming_aggregate::IncomingAggregateCandidate<
            'round,
        >,
    ) -> InvariantRuntimeView<'round>
    where
        'a: 'round,
    {
        let mut view = self.clone();
        view.incoming_candidate = Some(candidate);
        view
    }

    pub(crate) fn incoming_aggregate(
        &self,
    ) -> Option<(
        &'a dyn crate::validation::custom_rule::incoming_aggregate::IncomingAggregateIndexes,
        crate::validation::custom_rule::incoming_aggregate::IncomingAggregateCandidate<'a>,
    )> {
        self.incoming_indexes.zip(self.incoming_candidate)
    }

    pub fn with_unique_field_audit(
        mut self,
        findings: &'a [(
            crate::contracts::indexes::data::definition::DerivedIndexId,
            worth_foundational::facade::AspectValue,
        )],
    ) -> Self {
        self.unique_field_audit = findings;
        self
    }

    pub(crate) fn unique_field_duplicate(
        &self,
        index: crate::contracts::indexes::data::definition::DerivedIndexId,
    ) -> Option<&worth_foundational::facade::AspectValue> {
        self.unique_field_audit
            .iter()
            .find(|(id, _)| *id == index)
            .map(|(_, value)| value)
    }

    pub fn native_registrations(
        &self,
        point: crate::contracts::validation::data::execution::InvariantExecutionPoint,
    ) -> &[crate::contracts::validation::data::catalog::InvariantRegistration] {
        &self.schema_contract_runtime.invariant_points[point as usize]
    }

    pub(crate) fn rejudges_home_target(&self) -> bool {
        self.prior_registry.is_some()
    }

    pub fn performance_access(&self) -> super::metrics::InvariantMetrics<'a> {
        super::metrics::InvariantMetrics::new(
            self.counter_sink
                .unwrap_or(&self.instrumentation.complexity_counters),
        )
    }

    pub fn with_counter_sink<'round>(
        &self,
        counters: &'round std::sync::Mutex<
            crate::contracts::performance::data::runtime_complexity_counters::RuntimeComplexityCounters,
        >,
    ) -> InvariantRuntimeView<'round>
    where
        'a: 'round,
    {
        let mut view: InvariantRuntimeView<'round> = self.clone();
        view.counter_sink = Some(counters);
        view.shared_candidate_inputs = None;
        view
    }

    pub(crate) fn with_candidate_input_plan<'state>(
        &self,
        request: &super::InvariantExecutionRequest<'state>,
    ) -> InvariantRuntimeView<'state>
    where
        'a: 'state,
    {
        InvariantRuntimeView {
            selected_registry: self.selected_registry.clone(),
            prior_registry: self.prior_registry.clone(),
            custom_kernel_posture: self.custom_kernel_posture,
            commit_work_budget: self.commit_work_budget.clone(),
            config: std::sync::Arc::clone(&self.config),
            schema_contract_runtime: std::sync::Arc::clone(&self.schema_contract_runtime),
            instrumentation: self.instrumentation,
            counter_sink: self.counter_sink,
            shared_candidate_inputs:
                super::input_preparation::SharedCandidateInputs::from_installed(self, request)
                    .map(std::sync::Arc::new),
            #[cfg(test)]
            current_version_id: self.current_version_id,
            entity_count: self.entity_count,
            relation_count: self.relation_count,
            version_depth: self.version_depth,
            snapshot_pressure: self.snapshot_pressure,
            unique_field_audit: self.unique_field_audit,
            names: self.names,
            incoming_indexes: self.incoming_indexes,
            incoming_candidate: self.incoming_candidate,
            admission_time: self.admission_time,
            commit_origin: self.commit_origin,
        }
    }

    pub(crate) fn shared_candidate_inputs(
        &self,
    ) -> Option<std::sync::Arc<super::input_preparation::SharedCandidateInputs>> {
        self.shared_candidate_inputs.clone()
    }

    #[cfg(test)]
    pub(crate) const fn current_version_id(
        &self,
    ) -> crate::contracts::identity::data::primitives::VersionId {
        self.current_version_id
    }

    pub(crate) fn entity_aspect_plan(
        &self,
        kind_id: KindId,
    ) -> Option<
        &crate::contracts::schema::data::aspect_contracts::lowered_plan::LoweredAspectContractPlan,
    > {
        self.schema_contract_runtime
            .aspect_contract_plans
            .entity_plans
            .get(&kind_id)
    }

    pub(crate) const fn invariant_scale_inputs(&self) -> (usize, usize, usize, bool) {
        (
            self.entity_count,
            self.relation_count,
            self.version_depth,
            self.snapshot_pressure,
        )
    }
}
