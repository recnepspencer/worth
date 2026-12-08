//! Seam between execution and the publication audience.
//!
//! It carries the capability Publication uses to drive installed program
//! custody after source discovery and retained-read checks, and the workflow
//! owner vocabulary Publication alone drives: prepared definition,
//! instance, proposal and transition attempts and their adapters, and the
//! idempotency binding of capability workflow requests. The same capability
//! gates admitting capability access for an input a request already encoded
//! and reporting a request's own identity work. Boundary checks deny naming
//! this module outside execution and Publication, and the execution facade no
//! longer carries this vocabulary:
//!
//! ```compile_fail,E0432
//! use worth_query_execution::facade::workflow_advance::WorthQueryWorkflowAdvanceAdapter;
//! ```
//!
//! ```compile_fail,E0432
//! use worth_query_execution::facade::primary_graph::WorthQueryCapabilityWorkflowIdempotency;
//! ```

pub use worth_query_execution_contracts::facade::{
    program_publication_access, WorthQueryProgramPublicationAccess,
};

pub use worth_query_execution_lineage::facade::primary_graph::application_attempt::compare_and_commit::commit_outcome::denial::advancement::WorthQueryAdvancementDenialCommitExt;
pub use crate::domain_computation::primary_graph::application_contribution::producer::synchronous_outputs::capture::EffectProgramSynchronousOutputsExt;

pub use crate::domain_computation::primary_graph::application_installation::WorthQueryBoundProgramRecoverySource;
pub use crate::domain_computation::primary_graph::QueryLocalOperationHold;

mod warm_session_admission;
pub use warm_session_admission::WarmSessionAdmissionCache;

pub mod inbound_completion {
    use crate::facade::primary_graph::{
        WorthQueryInboundOccurrenceVerifier, WorthQueryInboundVerifierHandle,
        WorthQueryPrimaryGraphApplicationRuntime,
    };
    use std::sync::Arc;
    use worth_query_execution_contracts::facade::WorthQueryInboundVerifierInstallationDenial;
    use worth_query_installation::facade::{
        ApplicationSchema, WorthQueryInstalledApplicationOperation,
    };

    pub use worth_query_execution_query::facade::domain_computation::primary_graph::application_runtime::inbound_publication::atomic::{
        InboundCompletionRequest, InboundDomainPublication,
    };

    pub fn install<Schema: ApplicationSchema, Operation, Input>(
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        operation: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
        verifier: Arc<dyn WorthQueryInboundOccurrenceVerifier>,
        completion_operation: &'static str,
        publish: impl Fn(
                &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
                InboundCompletionRequest<'_, '_>,
            ) -> InboundDomainPublication
            + Send
            + Sync
            + 'static,
    ) -> Result<WorthQueryInboundVerifierHandle, WorthQueryInboundVerifierInstallationDenial> {
        runtime.inner.aftermath.install_verifier(
            &runtime.installed_schema().binding_identity(),
            runtime.inner.execution().authority_identity(),
            operation,
            verifier,
            Some((completion_operation, || {
                runtime
                    .inbound_mutations
                    .bind(operation.operation(), publish)
            })),
        )
    }
}

pub mod original_read_outputs {
    pub use crate::domain_computation::primary_graph::application_query::observed_source::capture_original_operation_source;
    pub use crate::domain_computation::primary_graph::WorthQueryOriginalReadOutputDenial;
}

pub mod recorded_correction {
    pub use crate::domain_computation::primary_graph::{
        WorthQueryCorrectionActionInputSelection, WorthQueryCorrectionCommandKey,
        WorthQueryCorrectionInputSelection, WorthQueryCorrectionIntent,
        WorthQueryPreparedCorrectionSource,
    };
}

pub mod capability_workflow {
    pub use crate::domain_computation::primary_graph::application_attempt::WorthQueryCapabilityWorkflowIdempotency;
}

pub mod signed_creation {
    pub use crate::domain_computation::primary_graph::application_attempt::WorthQuerySignedCreationAdapter;
}

pub mod workflow_definition_publication {

    pub use crate::domain_computation::primary_graph::{
        PerformedWorkflowDefinitionPublication, PreparedWorkflowDefinitionPublication,
        PublishedWorkflowDefinitionRef, WorkflowDefinitionBindingDenial,
        WorkflowDefinitionExpectedPredecessor, WorkflowDefinitionPreparationDenial,
        WorkflowDefinitionPublicationOutcome, WorthQueryWorkflowDefinitionPublicationAdapter,
    };
}

pub mod workflow_definition_retirement {
    pub use crate::domain_computation::primary_graph::{
        PerformedWorkflowDefinitionRetirement, PreparedWorkflowDefinitionRetirement,
        PublishedWorkflowDefinitionRef, WorkflowDefinitionPreparationDenial,
        WorkflowDefinitionRetirementOutcome, WorthQueryWorkflowDefinitionRetirementAdapter,
    };
}

pub mod workflow_instance {
    pub use crate::domain_computation::primary_graph::{
        PerformedWorkflowInstanceCancellation, PerformedWorkflowInstanceStart,
        PreparedWorkflowInstanceCancellation, PreparedWorkflowInstanceStart,
        PublishedWorkflowDefinitionRef, PublishedWorkflowInstanceRef,
        RetiredWorkflowDefinitionStart, SupersededWorkflowDefinitionStart,
        WorkflowInstanceCancellationOutcome, WorkflowInstancePreparationDenial,
        WorkflowInstanceStartOutcome, WorthQueryWorkflowInstanceAdapter,
        WorthQueryWorkflowInstanceDiscoveryIntent,
    };
    pub use worth_query_execution_contracts::facade::WorkflowInstanceBindingDenial;
}

pub mod workflow_advance {
    pub use crate::domain_computation::primary_graph::application_attempt::WorthQueryGuardedWorkflowOperationCustody;
    pub use crate::domain_computation::primary_graph::application_attempt::WorthQueryWorkflowActorContext;
    pub use crate::domain_computation::primary_graph::{
        PerformedWorkflowApproval, PerformedWorkflowAssessmentEvidence,
        PerformedWorkflowTransition, PreparedWorkflowAdvance, PreparedWorkflowAssessment,
        PreparedWorkflowOperation, PublishedWorkflowInstanceRef, PublishedWorkflowProposalRef,
        RequiredWorkflowActor, RequiredWorkflowApproval, RequiredWorkflowAssessment,
        RequiredWorkflowCondition, RequiredWorkflowEvidence, RequiredWorkflowOperation,
        RequiredWorkflowProposal, WorkflowApprovalBodyDenial, WorkflowApprovalBodyPreparation,
        WorkflowConditionOperand, WorkflowLocalActionKind, WorkflowOperationAuthority,
        WorkflowOperationAuthoritySlot, WorkflowProgressOutcome,
        WorkflowTransitionPreparationDenial, WorthQueryWorkflowAdvanceAdapter,
        WorthQueryWorkflowConditionSources,
    };
    pub use worth_query_execution_contracts::facade::{
        WorkflowApprovalDecision, WorkflowTransitionBindingDenial,
    };
}

pub mod workflow_birth {
    pub use crate::domain_computation::primary_graph::application_attempt::{
        RequiredWorkflowBirth, WorkflowBirthAuthority, WorkflowBirthAuthoritySlot,
        WorthQueryWorkflowBirthAdapter,
    };
}
pub mod workflow_succession {
    pub use crate::domain_computation::primary_graph::application_attempt::{
        RequiredWorkflowSuccession, WorkflowSuccessionAuthority, WorkflowSuccessionAuthoritySlot,
        WorkflowSuccessionTarget, WorthQueryWorkflowSuccessionAdapter,
    };
}

pub mod workflow_proposal {
    pub use crate::domain_computation::primary_graph::{
        PerformedWorkflowProposal, PreparedWorkflowProposal, PublishedWorkflowInstanceRef,
        PublishedWorkflowProposalRef, WorkflowProposalOutcome, WorkflowProposalPreparationDenial,
        WorthQueryWorkflowProposalAdapter,
    };
    pub use crate::domain_computation::primary_graph::{
        PreparedWorkflowCapturedInput, WorkflowCapturedInputContract, WorkflowCapturedInputDenial,
        WorkflowCapturedInputSource, WorkflowCapturedInputs,
    };
    pub use worth_query_execution_contracts::facade::WorkflowProposalBindingDenial;
}

/// Opaque original-discovery evidence for Publication's complete-set guard.
pub mod discovery_currentness {
    pub use crate::domain_computation::primary_graph::application_query::{
        WorthQueryRequiredSetCurrentnessDenial, WorthQueryRetainedQueryDependencies,
    };
}

pub mod operation_input_capture {
    pub use worth_query_execution_runtime::facade::WorthQueryOperationInputCaptureDenial;
}

/// Native descriptive principal pin; no actor id or grant extraction.
pub mod capability_command {
    pub use crate::domain_computation::primary_graph::authenticated_principal::WorthQueryCommandPrincipalPin;
}

/// Executable sealed graph shape used only by source publication.
pub mod synchronous_outputs {
    pub use crate::domain_computation::primary_graph::application_contribution::producer::synchronous_outputs::{default_producer_round_bounds, SynchronousOutputEdges, AppliedOutputParent, SynchronousOutputAssembly, SynchronousOutputFailure};
    pub use crate::domain_computation::primary_graph::application_contribution::synchronous_outputs::SynchronousDiscoveredOutputRoot;
}

pub mod authored_edit {
    pub use worth_query_execution_attempt::facade::authored_resolution_purpose::AuthoredEnvelopeResolutionPurpose;
        pub use worth_query_execution_query::facade::domain_computation::primary_graph::application_contribution::authored_edit::{
            order_authored_stages, stage_admission_refusal, with_resolved_edit_envelope,
            AuthoredEditStageAdmission, AuthoredEditStageContext as AuthoredStageDiscoveryContext,
            AuthoredEnvelopeResolution, AuthoredEnvelopeResolutionDenial, AuthoredStageDiscovery,
            AuthoredStageExecutionCause, AuthoredStageExecutionDenial, AuthoredStageImage,
            AuthoredStageRun, AuthoredStageRunSlot, CapturedAuthoredEditStage, DeclaredEditDependency,
            DeclaredEditOrderRefusal, DeclaredEditParticipant, DeclaredEditReadScope,
            DeclaredEditScopeCycle, DeclaredEditStage, DeclaredQueryRead, RetainedAuthoredStageResult,
            UnseenAuthoredEnvelope,
        };
}

pub mod original_operation {
    pub use crate::domain_computation::primary_graph::application_query::observed_source::{
        WorthQueryOriginalSourceData, WorthQueryReadmittedOriginalSource,
    };
    pub use crate::domain_computation::primary_graph::query_obligations::{
        QueryOriginalOperationData, QueryOriginalOperationPosition,
    };
    pub use crate::domain_computation::primary_graph::{
        WorthQueryOriginalOperationDenial, WorthQueryOriginalOperationOwner,
    };
}
