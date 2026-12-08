pub use worth_foundational::facade::ProducerPublicationOwnership;
use worth_query_declaration::facade::application_operation::{
    ApplicationMutationBinding, ApplicationMutationInputScope, ApplicationMutationScopeResolution,
    ApplicationQueryMutationSource, WorthQueryApplicationOutputRole, WorthQueryExactlyOneOutput,
};
use worth_query_declaration::facade::application_query::ApplicationQueryBinding;
use worth_query_declaration::facade::application_schema::ApplicationStructuredValueBinding;
use worth_query_execution_contracts::facade::WorthQueryDecisionContextDependencies;
use worth_query_execution_contracts::facade::WorthQueryProducerInputReuseContract;
use worth_query_installation::facade::ApplicationSchema;

pub mod demand;
pub mod synchronous_outputs;
pub use demand::VerifiedAppliedParent;
use worth_query_execution_lineage::facade::domain_computation::primary_graph::application_contribution::producer::denial_value;
pub use demand::MatchedRequiredPredecessors;
pub use demand::{CurrentBasis, CurrentProof};
pub use demand::{
    WorthQueryAdmittedOutputDemand, WorthQueryOriginalOutputDemand, WorthQueryOutputDemandAdvance,
    WorthQueryOutputDemandDenial, WorthQueryOutputDemandDenialKind,
    WorthQueryOutputDemandRecoveryPosture, WorthQueryOutputReadCleanup,
    WorthQueryOutputReadCloseDenial, WorthQueryOutputSettlementProvenanceDenial,
    WorthQuerySelectedApplicationProducer,
};
pub use denial_value::{
    WorthQueryProducerDenialDeclaration, WorthQueryProducerDenialDecodeDenial,
    WorthQueryProducerDenialEncodingRefusal, WorthQueryProducerDenialProjection,
    WorthQueryProducerDenialValue, WorthQueryProjectedProducerDenial,
    WorthQueryRecordedProducerDenialEncodingRefusal, WorthQueryRecordedProducerDenialValue,
    WorthQueryUndeclaredProducerDenial,
};
pub mod execution;
pub use execution::unpublished::PendingProducerPublication;
pub use execution::prepared_plan::OwnerPlan;
use execution::{InstalledProducerExecutor, TypedInstalledProducer};
pub use worth_query_execution_lineage::facade::domain_computation::primary_graph::application_contribution::producer::output_equivalence_contract;
pub mod output_evaluation;
pub use output_equivalence_contract::WorthQueryProducerOutputEquivalence;
pub use output_evaluation::ProducerOutputEvaluation;
pub use output_evaluation::WorthQueryProducerEvaluationIneligibility;
pub use output_evaluation::{ComparedProducerOutput, ProducerOutputEvaluationState};
pub mod observation_reads;
pub use observation_reads::{
    WorthQueryProducerObservationReadContract, WorthQueryProducerObservationReadDenial,
    WorthQueryProducerObservationReadOperation,
};

pub use worth_query_execution_lineage::facade::primary_graph::application_contribution::{
    WorthQueryProducerCommitAuthority, WorthQueryProducerInvariantRequirement,
};
mod readiness;
mod source_qualification_runtime;
pub use readiness::{
    evaluate_output_readiness, install_output_readiness_routes, PendingOutputReadiness,
    TypedPendingOutputReadiness, WorthQueryInstalledOutputReadinessRoutes,
};
pub mod scheduling;
use worth_query_execution_lineage::facade::domain_computation::primary_graph::application_contribution::producer::source_qualification;
pub use scheduling::{
    schedule_output_producer, schedule_output_producer_on_selected,
    WorthQueryInstalledOutputProducerRoutes,
};
pub use source_qualification::QualifiedOutputSource;

pub use worth_query_declaration::facade::application_program::{
    WorthQueryApplicationOutputDemand, WorthQueryProducerApplicability,
    WorthQueryProducerLifecyclePosture, WorthQueryProducerOutputFamily,
};

type FamilySource<Schema, Family> = <Family as WorthQueryProducerOutputFamily<Schema>>::Source;
type QueryValue<Schema, Binding> =
    <<Binding as ApplicationQueryBinding<Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value;

/// The source types of an authored producer, derived from its output family.
pub trait WorthQueryProducerSpec<Schema: ApplicationSchema> {
    type Source: ApplicationQueryBinding<Schema, Query = Self::SourceQuery>;
    type SourceQuery;
    type SourceValue;
}

impl<Schema, Binding> WorthQueryProducerSpec<Schema> for Binding
where
    Schema: ApplicationSchema,
    Binding: WorthQueryApplicationProducerBinding<Schema>,
{
    type Source = FamilySource<Schema, Binding::OutputFamily>;
    type SourceQuery = <Self::Source as ApplicationQueryBinding<Schema>>::Query;
    type SourceValue = QueryValue<Schema, Self::Source>;
}

pub type ProducerSourceBinding<Schema, Binding> =
    <Binding as WorthQueryProducerSpec<Schema>>::Source;
pub type ProducerSourceQuery<Schema, Binding> =
    <Binding as WorthQueryProducerSpec<Schema>>::SourceQuery;
pub type ProducerSourceValue<Schema, Binding> =
    <Binding as WorthQueryProducerSpec<Schema>>::SourceValue;

pub use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_contribution::producer::WorthQueryWorkflowAssessmentPosture;

/// Assessment meaning owned by the installed output-family contract rather
/// than selected by a workflow caller.
pub trait WorthQueryWorkflowAssessmentOutputFamily<Schema>:
    WorthQueryProducerOutputFamily<Schema>
where
    Schema: ApplicationSchema,
{
    fn assessment_posture(
        source: &QueryValue<Schema, Self::Source>,
    ) -> WorthQueryWorkflowAssessmentPosture;
}

pub trait WorthQueryApplicationProducerProvider<Schema, Binding>: Send + Sync + 'static
where
    Schema: ApplicationSchema,
    Binding: WorthQueryApplicationProducerBinding<Schema>,
{
    const SEMANTIC_IDENTITY: &'static str;

    /// The declared canonical binding of the operation's domain denial, or
    /// `WorthQueryUndeclaredProducerDenial`. A rejected decision carries the
    /// encoded value to the demand's caller, who decodes it with this binding.
    type DenialValue: WorthQueryProducerDenialDeclaration<
        <Binding::Operation as ApplicationMutationBinding<Schema>>::Denial,
    >;

    fn operation_input(
        &self,
        source: &ProducerSourceValue<Schema, Binding>,
    ) -> <Binding::Operation as ApplicationMutationBinding<Schema>>::Input;

    fn idempotency_key(
        &self,
        source: &ProducerSourceValue<Schema, Binding>,
        source_identity: &[u8; 32],
    ) -> <Binding::Operation as ApplicationMutationBinding<Schema>>::IdempotencyKey;

    /// Optional domain-owned words for a rejected producer decision. This is
    /// diagnostic text beside the declared `DenialValue`, never an authority.
    /// Static text bounds retained diagnostic storage; no Debug text is parsed.
    fn domain_denial_reason(
        &self,
        _denial: &<Binding::Operation as ApplicationMutationBinding<Schema>>::Denial,
    ) -> Option<&'static str> {
        None
    }
}

pub trait WorthQueryApplicationProducerBinding<Schema>: Sized + 'static
where
    Schema: ApplicationSchema,
{
    type Operation: ApplicationMutationBinding<
        Schema,
        SourceExpectation = ApplicationQueryMutationSource<
            <FamilySource<Schema, Self::OutputFamily> as ApplicationQueryBinding<Schema>>::Query,
        >,
        Input: ApplicationMutationInputScope<Schema, Self::Operation> + Clone + Send + Sync,
        ScopeBinding: ApplicationMutationScopeResolution<
            Schema,
            <Self::Operation as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
        >,
        Denial: std::fmt::Debug,
    >;
    type OutputFamily: WorthQueryProducerOutputFamily<Schema>;
    type Provider: WorthQueryApplicationProducerProvider<Schema, Self>;
    /// The fixed role of the operation's output contract that every commit
    /// binds to the family's entity. A role the contract does not declare,
    /// an at-most-one role, or a role of another entity fails to compile.
    type OutputRole: WorthQueryApplicationOutputRole<
        Schema = Schema,
        Contract = <Self::Operation as ApplicationMutationBinding<Schema>>::Output,
        Entity = <Self::OutputFamily as WorthQueryProducerOutputFamily<Schema>>::Entity,
        Cardinality = WorthQueryExactlyOneOutput,
    >;

    const IDENTITY: &'static str;
    const APPLICABILITY: &'static [WorthQueryProducerApplicability];
    /// Invariants each publication must satisfy before it is admitted. A
    /// requirement is met when its rule passes, or when Relational proves the
    /// publication touches no kind in the rule's declared closure. A rule
    /// scoped out for any other reason, or missing, refuses the publication.
    const REQUIRED_INVARIANTS: &'static [WorthQueryProducerInvariantRequirement];
    const REUSE_POLICY: &'static str;
    /// SourceScopeCascade opts complete publications into authored cascade
    /// retirement. Installation requires an entity-specific source query scope.
    const OWNERSHIP: ProducerPublicationOwnership = ProducerPublicationOwnership::Independent;
    const PREDECESSOR_READS: Option<WorthQueryProducerObservationReadContract<Schema>> = None;
    /// Declared readonly observations of the admitted original C, not old consumed inputs.
    const ORIGINAL_READS: Option<WorthQueryProducerObservationReadContract<Schema>> = None;
    /// A settlement-only producer already promises a deterministic evaluation
    /// from authored inputs. Its exact result is eligible for the ordinary
    /// input cutoff without declaring a second determinism contract.
    const INPUT_REUSE: Option<WorthQueryProducerInputReuseContract> = if Self::MERGE_ONLY {
        Some(WorthQueryProducerInputReuseContract::canonical_bitwise(
            WorthQueryDecisionContextDependencies::NONE,
        ))
    } else {
        None
    };

    /// The producer's semantic result is a deterministic function of its
    /// authored inputs. A producer whose result depends on previous output
    /// state must carry that state as an authored input to make this promise.
    const FRESH_EVALUATION: bool = false;

    /// Install this fresh operation for atomic branch settlement only.
    /// Ordinary edits still select the ordinary binding for this applicability.
    const MERGE_ONLY: bool = false;

    /// Complete fresh families whose strict prerequisite publications may be
    /// read through `DecisionReader::current_output` during settlement.
    const SETTLED_UPSTREAM_FAMILIES: &'static [&'static str] = &[];

    const MANAGED_INDEX_READS: &'static [WorthQueryProducerManagedIndexRead] = &[];

    /// The pure input preparation owned by this family. Configuration installs
    /// its original handler through `producer_with_input_capture`.
    fn input_capture() -> Option<WorthQueryProducerInputCaptureContract<Schema>> {
        None
    }

    /// Opt in to a bounded actual output-field evaluation. The field must belong
    /// to this producer's exactly-one output role; this grants no disclosure.
    fn output_equivalence() -> Option<WorthQueryProducerOutputEquivalence<Schema, Self::OutputRole>>
    {
        None
    }
}

pub(crate) use super::super::application_query::managed_index::ProducerIndexBasis;
pub use super::super::application_query::managed_index::WorthQueryProducerManagedIndexRead;
pub mod input_capture;
pub use input_capture::InputCaptureMeaning;
pub use input_capture::{
    WorthQueryCapturedProducerInputs, WorthQueryProducerInputCaptureContract,
    WorthQueryProducerInputCaptureHandler, WorthQueryProducerInputReader,
};
pub mod registry;
mod settlement_history;
pub use registry::DeclaredProducerBinding;
pub use registry::InstalledProducerEdition;
pub use registry::PendingProducerRegistry;
pub use registry::WorthQueryInstalledApplicationProducerRegistry;
pub(crate) use settlement_history::predates_settlement;

pub use source_qualification::OutputSourceAddress;
#[cfg(test)]
#[path = "producer_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;

pub use registry::RefusedProducerSeal;
