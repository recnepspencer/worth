use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use worth_query_execution_contracts::facade::WorthQuerySourceExpectationKind;
use worth_query_execution_lineage::facade::ports::BoundSourceExpectationInternalPort as _;
use worth_query_execution_lineage::facade::ports::SourceExpectationDenialInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
mod admission;
mod affinity;
mod applied;
pub mod pending;
pub use affinity::parameter_denial;
pub use pending::WorthQueryPendingSourceExpectation;

use super::*;
use crate::domain_computation::authorization::WorthQueryOperationAdmissionIdentity;

use crate::domain_computation::primary_graph::WorthQueryAdmittedApplicationOperation;
use crate::domain_computation::primary_graph::WorthQueryApplicationObservedFact;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphLayout;

struct CheckedSourceAffinity<'a> {
    layout: &'a WorthQueryPrimaryGraphLayout,
    selected_product: crate::basis::WorthQueryProductBranchReadIdentity,
    expected_query_identifier: &'static str,
}

/// Source facts prepared for exactly one admitted operation before its handler
/// or stable-output publication can consume them.
pub struct PreparedObservedSourceExpectation {
    context: Option<super::ObservedQueryExpressionContext>,
    admission_identity: WorthQueryOperationAdmissionIdentity,
    selected_product: crate::basis::WorthQueryProductBranchReadIdentity,
    observed_product: crate::basis::WorthQueryProductBranchReadIdentity,
    bound: WorthQueryBoundSourceExpectation,
    facts: Vec<WorthQueryApplicationObservedFact>,
}

/// Exact source facts for a stable output. The facts remain inside this owner
/// until the selected native read and input cutoff consume the whole binding.
pub struct BoundStableObservedSourceFacts {
    admission_identity: WorthQueryOperationAdmissionIdentity,
    selected_product: crate::basis::WorthQueryProductBranchReadIdentity,
    observed_product: crate::basis::WorthQueryProductBranchReadIdentity,
    bound: WorthQueryBoundSourceExpectation,
    facts: Vec<WorthQueryApplicationObservedFact>,
}

impl PreparedObservedSourceExpectation {
    /// Descriptive partition coordinate for selecting the existing owner
    /// candidate before this move-only source is consumed.
    pub const fn partition_identity(&self) -> [u8; 32] {
        self.bound.partition_identity()
    }

    fn matches_admission<Schema, Operation, Input, Scope>(
        &self,
        admission: &WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    ) -> bool {
        self.admission_identity == admission.admission_identity()
            && admission
                .graph_work()
                .mutation_product()
                .is_some_and(|product| {
                    self.selected_product
                        .matches_observation(product.observation())
                })
    }

    pub fn consume_into<Schema, Operation, Input, Scope>(
        self,
        admission: &mut WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    ) -> Result<WorthQueryBoundSourceExpectation, WorthQuerySourceExpectationDenial> {
        if !self.matches_admission(admission) {
            return Err(WorthQuerySourceExpectationDenial::from_kind_and_subject(
                WorthQuerySourceExpectationDenialKind::ForeignOperation,
                "prepared source expectation",
            ));
        }
        admission.bind_source_partition(self.bound.partition_identity_bytes());
        admission.bind_source_expectation_kind(self.bound.kind());
        admission.bind_source_facts(self.facts, self.context);
        Ok(self.bound)
    }

    pub fn consume_stable<Schema, Operation, Input, Scope>(
        self,
        admission: &WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    ) -> Result<BoundStableObservedSourceFacts, WorthQuerySourceExpectationDenial> {
        // Stable producer cutoffs do not execute authored body requirements.
        // Never silently discard values required by that body.
        if admission
            .allowed_graph_contract()
            .body()
            .is_some_and(|body| body.requires_query_context())
        {
            return Err(WorthQuerySourceExpectationDenial::from_kind_and_subject(
                WorthQuerySourceExpectationDenialKind::SourceContractMismatch,
                "query-context body is not a stable producer cutoff",
            ));
        }
        if !self.matches_admission(admission)
            || !admission
                .graph_work()
                .mutation_product()
                .is_some_and(|product| {
                    self.observed_product
                        .matches_observation(product.observation())
                })
        {
            return Err(WorthQuerySourceExpectationDenial::from_kind_and_subject(
                WorthQuerySourceExpectationDenialKind::ForeignOperation,
                "prepared source expectation",
            ));
        }
        Ok(BoundStableObservedSourceFacts {
            admission_identity: self.admission_identity,
            selected_product: self.selected_product,
            observed_product: self.observed_product,
            bound: self.bound,
            facts: self.facts,
        })
    }
}

impl BoundStableObservedSourceFacts {
    /// Consume the exact operation binding after the publisher retained its
    /// newly funded suffix. No descriptive payload can issue this binding.
    pub fn finish_stable<Schema, Operation, Input, Scope>(
        self,
        admission: &WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    ) -> Result<WorthQueryBoundSourceExpectation, WorthQuerySourceExpectationDenial> {
        if !self.matches_operation(admission) {
            return Err(WorthQuerySourceExpectationDenial::from_kind_and_subject(
                WorthQuerySourceExpectationDenialKind::ForeignOperation,
                "prepared source expectation",
            ));
        }
        Ok(self.bound)
    }

    pub fn matches_operation<Schema, Operation, Input, Scope>(
        &self,
        admission: &WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    ) -> bool {
        self.admission_identity == admission.admission_identity()
            && admission
                .graph_work()
                .mutation_product()
                .is_some_and(|product| {
                    self.selected_product
                        .matches_observation(product.observation())
                        && self
                            .observed_product
                            .matches_observation(product.observation())
                })
    }

    pub fn matches_admission_identity_and_product(
        &self,
        admission_identity: WorthQueryOperationAdmissionIdentity,
        mutation_product: Option<&crate::basis::WorthQueryProductBranchLease>,
    ) -> bool {
        self.admission_identity == admission_identity
            && mutation_product.is_some_and(|product| {
                self.selected_product
                    .matches_observation(product.observation())
                    && self
                        .observed_product
                        .matches_observation(product.observation())
            })
    }

    pub const fn bound_source(&self) -> WorthQueryBoundSourceExpectation {
        self.bound
    }

    pub fn source_facts(&self) -> &[WorthQueryApplicationObservedFact] {
        &self.facts
    }
}

impl<Schema>
    crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: worth_query_installation::facade::ApplicationSchema,
{
    pub fn bind_application_source_expectation<Binding, Scope>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        admission: &mut WorthQueryAdmittedApplicationOperation<
            Schema,
            Binding::Operation,
            Binding::Input,
            Scope,
        >,
        source: WorthQueryObservedSource<
            <Binding::SourceExpectation as worth_query_declaration::facade::application_operation::ApplicationMutationSourceExpectation<Schema>>::Query,
        >,
        input: &Binding::Input,
    ) -> Result<WorthQueryPendingSourceExpectation<<Binding::SourceExpectation as worth_query_declaration::facade::application_operation::ApplicationMutationSourceExpectation<Schema>>::Query>, WorthQuerySourceExpectationDenial>
    where
        Binding: worth_query_declaration::facade::application_operation::ApplicationMutationBinding<
            Schema,
        >,
{
        let identity = source.idempotency_identity().bytes();
        self.bind_checked_source_expectation::<Binding, Scope>(
            phase,
            admission,
            source,
            identity,
            input,
            WorthQuerySourceExpectationKind::Row,
        )
    }

    pub fn bind_application_result_set_expectation<Binding, Scope>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        admission: &mut WorthQueryAdmittedApplicationOperation<
            Schema,
            Binding::Operation,
            Binding::Input,
            Scope,
        >,
        result_set: WorthQueryObservedResultSet<
            <Binding::SourceExpectation as worth_query_declaration::facade::application_operation::ApplicationMutationSourceExpectation<Schema>>::Query,
        >,
        input: &Binding::Input,
    ) -> Result<WorthQueryPendingSourceExpectation<<Binding::SourceExpectation as worth_query_declaration::facade::application_operation::ApplicationMutationSourceExpectation<Schema>>::Query>, WorthQuerySourceExpectationDenial>
    where
        Binding: worth_query_declaration::facade::application_operation::ApplicationMutationBinding<
            Schema,
        >,
{
        use worth_query_execution_attempt::facade::ports::ObservedResultSetInternalPort as _;
        let identity = result_set.idempotency_identity();
        self.bind_checked_source_expectation::<Binding, Scope>(
            phase,
            admission,
            result_set.into_source(),
            identity,
            input,
            WorthQuerySourceExpectationKind::ResultSet,
        )
    }

    /// The installed producer calls this before handler contact. Both fresh
    /// execution and stable output use its checked fact construction.
    pub fn prepare_application_source_expectation<Binding, Scope>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        admission: &WorthQueryAdmittedApplicationOperation<
            Schema,
            Binding::Operation,
            Binding::Input,
            Scope,
        >,
        source: WorthQueryObservedSource<
            <Binding::SourceExpectation as worth_query_declaration::facade::application_operation::ApplicationMutationSourceExpectation<Schema>>::Query,
        >,
        input: &Binding::Input,
    ) -> Result<PreparedObservedSourceExpectation, WorthQuerySourceExpectationDenial>
    where
        Binding: worth_query_declaration::facade::application_operation::ApplicationMutationBinding<
            Schema,
        >,
    {
        self.validate_source_admission(admission, Binding::IDENTITY)?
            .prepare::<Binding>(phase, source, input)
    }

    fn bind_checked_source_expectation<Binding, Scope>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        admission: &mut WorthQueryAdmittedApplicationOperation<Schema, Binding::Operation, Binding::Input, Scope>,
        source: WorthQueryObservedSource<<Binding::SourceExpectation as worth_query_declaration::facade::application_operation::ApplicationMutationSourceExpectation<Schema>>::Query>,
        identity: [u8; 32],
        input: &Binding::Input,
        kind: WorthQuerySourceExpectationKind,
    ) -> Result<WorthQueryPendingSourceExpectation<<Binding::SourceExpectation as worth_query_declaration::facade::application_operation::ApplicationMutationSourceExpectation<Schema>>::Query>, WorthQuerySourceExpectationDenial>
    where Binding: worth_query_declaration::facade::application_operation::ApplicationMutationBinding<Schema>,
{
        self.readmit_mutable_source_admission(admission, Binding::IDENTITY)?
            .bind::<Binding>(phase, source, identity, input, kind)
    }
}

mod court_doors_for_test {
    use super::*;

    impl<Schema>
        crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>
    where
        Schema: worth_query_installation::facade::ApplicationSchema,
    {
        #[doc(hidden)]
        pub fn prepare_application_source_expectation_for_test<Binding, Scope>(
            &self,
            phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
            admission: &WorthQueryAdmittedApplicationOperation<
                Schema,
                Binding::Operation,
                Binding::Input,
                Scope,
            >,
            source: WorthQueryObservedSource<
                <Binding::SourceExpectation as worth_query_declaration::facade::application_operation::ApplicationMutationSourceExpectation<Schema>>::Query,
            >,
            input: &Binding::Input,
        ) -> Result<PreparedObservedSourceExpectation, WorthQuerySourceExpectationDenial>
        where
            Binding:
                worth_query_declaration::facade::application_operation::ApplicationMutationBinding<
                    Schema,
                >,
        {
            Self::prepare_application_source_expectation::<Binding, Scope>(
                self, phase, admission, source, input,
            )
        }
    }
}
