use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
mod admitted_projection;
mod attempt_progression;
mod denial;
pub(super) mod durable_decision;
mod invoker_isolation;
mod outcome_application;
mod processing;
mod provider_commit_deferred;
pub(super) mod recovered_original;
mod reentry_counts;
pub(crate) mod sealed_commit;
pub(super) mod temporal_idempotency;
mod wake_retirement;
pub(in crate::domain_computation::primary_graph::conditional_operation) use denial::WorthQueryTemporalReentryDenial;
pub(in crate::domain_computation::primary_graph::conditional_operation) use invoker_isolation::isolate_invoker;
pub(super) use processing::reenter_retained_wakes;
pub(super) use reentry_counts::WorthQueryTemporalReentryCounts;
#[cfg(test)]
mod tests;

use worth_query_installation::facade::{
    ApplicationSchema, WorthQueryInstalledApplicationOperation, WorthQueryTemporalIntentCandidate,
};

use super::operation_invocation::{
    WorthQueryTemporalDueFieldWriter, WorthQueryTemporalOccurrenceOutcome,
    WorthQueryTemporalOperationExecution, WorthQueryTemporalOperationInvoker,
};
use super::reconstruction_authority::{
    WorthQueryTemporalPrincipalSource, WorthQueryTemporalReconstructionAccess,
};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;

pub enum WorthQueryTemporalReentryOutcome {
    ProductPreparationPending(crate::domain_computation::WorthQueryProductPreparationPending),
    ProductPreparationRefused(crate::domain_computation::WorthQueryProductPreparationRefused),
    CleanupRequired(Box<super::super::WorthQueryApplicationCleanupRequired>),
    ProductStale(crate::domain_computation::WorthQueryProductStaleApplication),
    ProductUnpublished(crate::domain_computation::WorthQueryProductUnpublishedApplication),
    NoEffect(crate::domain_computation::primary_graph::WorthQueryApplicationNoEffectCause),
    Committed(Option<worth_foundational::facade::DurableCompositeCommitIdentity>),
    AlreadyCommitted(Option<worth_foundational::facade::DurableCompositeCommitIdentity>),
    Obsolete,
    RetiredNoEffect,
    RetryableFailure(super::WorthQueryConditionalReentryFailure),
    RetryableCommitFailure(
        crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenialKind,
    ),
    RetryableExecutionControlStopped(
        crate::domain_computation::WorthQueryProviderSessionControlStopKind,
    ),
    SnapshotCapacityBackpressured {
        maximum_active_snapshots: usize,
    },
    RetentionCapacityBackpressured,
    TerminalFailure(WorthQueryTemporalTerminalFailure),
    ProviderCommitBackpressured(
        crate::domain_computation::primary_graph::WorthQueryApplicationCommitDeferred,
    ),
    ControlStopped(WorthQueryTemporalControlStop),
    Indeterminate(super::WorthQueryConditionalReentryFailure),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryTemporalControlStop {
    Cancelled,
    TimedOut,
    Authorization(crate::domain_computation::primary_graph::WorthQueryOperationAuthorizationDenial),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryTemporalTerminalFailure {
    CustomInvariant(crate::domain_computation::InvariantViolationFields),
    ApplicationCommit(
        crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenialKind,
    ),
    ApplicationExecution {
        stage: crate::domain_computation::primary_graph::WorthQueryApplicationCommitDenialStage,
        cause: Result<
            crate::domain_computation::WorthQueryProviderSessionDenialKind,
            crate::domain_computation::WorthQueryProviderSessionControlStopKind,
        >,
    },
    Admission(WorthQueryTemporalAdmissionTerminalFailure),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryTemporalAdmissionTerminalFailure {
    Principal(crate::domain_computation::primary_graph::WorthQueryPrincipalResolutionDenialKind),
    Entity(crate::domain_computation::primary_graph::WorthQueryEntityResolutionRefusalKind),
    Authorization(crate::domain_computation::primary_graph::WorthQueryOperationAuthorizationDenial),
    Projection(crate::domain_computation::primary_graph::WorthQueryOperationProjectionDenialKind),
    Invariant(worth_query_execution_lineage::facade::primary_graph::invariant_projection::WorthQueryInvariantProjectionDenialKind),
}

pub(super) struct WorthQueryTemporalReentryAttempt<Input> {
    pub(super) outcome: WorthQueryTemporalReentryOutcome,
    pub(super) rescheduled: Option<WorthQueryTemporalOccurrenceOutcome<Input>>,
    pub(super) continuation_identity:
        Option<super::signal_decision_reentry::WorthQueryConditionalContinuationIdentity>,
    pub(super) admission_canonical_work:
        worth_query_installation::facade::WorthQueryCanonicalWorkEvidence,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn reenter_temporal_operation<
    Schema,
    Operation,
    Input,
    Scope,
    PrincipalBinding,
    PrincipalMapping,
    Principal,
    PrincipalIdentity,
    PrincipalIdentityBinding,
    ScopeField,
    ScopeValue,
    PrincipalSource,
    QueryAuthorization,
    Invoker,
    IntentEntity,
    IdentityField,
    IdentityValue,
    RevisionField,
    RevisionValue,
    LifecycleField,
    LifecycleValue,
    Authorization,
    DueField,
    Clock,
>(
    request_execution: &worth_execution::ExecutionRequest<'_, '_>,
    phase: &WorthQueryAdvancementPhase<'_>,

    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    product: &crate::basis::WorthQueryProductBranchLease,
    operation: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
    access: &WorthQueryTemporalReconstructionAccess<
        Schema,
        PrincipalBinding,
        PrincipalMapping,
        Principal,
        PrincipalIdentity,
        PrincipalIdentityBinding,
        Scope,
        ScopeField,
        ScopeValue,
        PrincipalSource,
        QueryAuthorization,
    >,
    execution: &WorthQueryTemporalOperationExecution<
        Schema,
        Operation,
        Input,
        Scope,
        Invoker,
        IntentEntity,
        IdentityField,
        IdentityValue,
        RevisionField,
        RevisionValue,
        LifecycleField,
        LifecycleValue,
        Authorization,
        DueField,
    >,
    candidate: &WorthQueryTemporalIntentCandidate<Clock, Input>,
    observed_coordinate: u64,
    runtime_binding: &super::canonical_identity::WorthQueryTemporalRuntimeBindingIdentity,
) -> Result<
    WorthQueryTemporalReentryAttempt<Input>,
    super::super::query_obligations::QueryObligationDenial,
>
where
    Schema: ApplicationSchema,
    Operation: 'static,
    Input: Clone + Send + Sync + 'static,
    PrincipalIdentity: 'static,
    PrincipalIdentityBinding:
        worth_query_installation::facade::ApplicationIdentityScalarValueBinding<
            Value = PrincipalIdentity,
        >,
    ScopeField: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
        Entity = Scope,
        Value = ScopeValue,
    >,
    ScopeField::Binding:
        worth_query_installation::facade::ApplicationScalarValueBinding<Value = ScopeValue>,
    ScopeValue: Clone,
    PrincipalSource: WorthQueryTemporalPrincipalSource<Schema>,
    Invoker: WorthQueryTemporalOperationInvoker<Schema, Operation, Input, Scope>,
    IdentityField: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
        Entity = IntentEntity,
        Value = IdentityValue,
    >,
    IdentityField::Binding: worth_query_installation::facade::ApplicationReadableScalarValueBinding<
        Value = IdentityValue,
    >,
    IdentityValue: Clone,
    RevisionField: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
        Entity = IntentEntity,
        Value = RevisionValue,
    >,
    RevisionField::Binding: worth_query_installation::facade::ApplicationReadableScalarValueBinding<
            Value = RevisionValue,
        > + worth_query_installation::facade::WorthQueryTemporalIntentRevisionValue,
    RevisionValue: Clone,
    LifecycleField: worth_query_declaration::facade::application_schema::fragment::RecordSelection<
        Entity = IntentEntity,
        Value = LifecycleValue,
    >,
    LifecycleField::Binding:
        worth_query_installation::facade::ApplicationReadableScalarValueBinding<
            Value = LifecycleValue,
        >,
    LifecycleValue: Clone,
    Authorization: super::WorthQueryTemporalOperationAuthorization<Schema, Operation, Input, Scope>,
    RevisionField::WriteMarker:
        worth_query_declaration::facade::application_schema::OperationWrites<Operation>,
    LifecycleField::WriteMarker:
        worth_query_declaration::facade::application_schema::OperationWrites<Operation>,
    DueField: WorthQueryTemporalDueFieldWriter<Schema, IntentEntity, Operation>,
{
    let selected = product.observation();
    let durable_product = selected.owner_identity().durable().map(|owner| {
        worth_foundational::facade::DurableProductBranchIncarnation::from_recorded(
            owner,
            selected.lifecycle_incarnation().ordinal(),
        )
    });
    let scope = match selected.owner_identity().durable() {
        Some(owner) => temporal_idempotency::TemporalIdempotencyScope::Home {
            owner,
            branch: selected.branch_identity().name().as_str(),
            incarnation: selected.lifecycle_incarnation().ordinal(),
        },
        None => temporal_idempotency::TemporalIdempotencyScope::ProcessLocal,
    };
    let idempotency =
        match temporal_idempotency::prepare_temporal_idempotency(runtime_binding, candidate, scope)
        {
            Ok(idempotency) => idempotency,
            Err(denial) => {
                return Ok(WorthQueryTemporalReentryAttempt {
                    continuation_identity: None,
                    rescheduled: None,
                    outcome: WorthQueryTemporalReentryOutcome::RetryableFailure(
                        super::WorthQueryConditionalReentryFailure::Idempotency(denial),
                    ),
                    admission_canonical_work:
                        worth_query_installation::facade::WorthQueryCanonicalWorkEvidence::zero(),
                })
            }
        };
    let continuation_identity = Some(
        super::signal_decision_reentry::WorthQueryConditionalContinuationIdentity {
            key: *idempotency.binding().key_identity(),
            intent: *idempotency.binding().intent_identity(),
            product: durable_product,
        },
    );
    let admission_canonical_work = idempotency.canonical_work();
    let joined = match runtime.installed_program_support() {
        Some(support) => {
            use super::super::query_obligations::history::QueryConditionalRetryAdmission as Admission;
            match support.lifecycle().admit_conditional_retry(
                request_execution,
                *idempotency.binding().key_identity(),
                *idempotency.binding().intent_identity(),
                durable_product,
            )? {
                Admission::Ordinary => None,
                Admission::JoinedOriginal(original) => Some(original),
            }
        }
        None => None,
    };
    if let Some(outcome) = recovered_original::continue_recovered_original(
        request_execution,
        runtime,
        product,
        idempotency.binding(),
        joined,
    ) {
        return Ok(WorthQueryTemporalReentryAttempt {
            outcome,
            rescheduled: None,
            continuation_identity,
            admission_canonical_work,
        });
    }
    use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
    match runtime
        .inner
        .runtime
        .primary_provider_ref()
        .live_conditional_key_fate(&product.publication_binding(), idempotency.binding())
    {
        Ok(Some(fate)) => {
            let outcome = recovered_original::outcome_for_resolved_key_fate(fate)
                .expect("live_conditional_key_fate never returns RecoveredUnpublished");
            return Ok(WorthQueryTemporalReentryAttempt {
                outcome,
                rescheduled: None,
                continuation_identity,
                admission_canonical_work,
            });
        }
        Err(_) => {
            return Ok(WorthQueryTemporalReentryAttempt {
                outcome: recovered_original::live_fate_unavailable(),
                rescheduled: None,
                continuation_identity,
                admission_canonical_work,
            });
        }
        Ok(None) => {}
    }
    let result = attempt_progression::try_reentry(
        request_execution,
        phase,
        runtime,
        product,
        operation,
        access,
        execution,
        candidate,
        observed_coordinate,
        &idempotency,
    );
    let (outcome, rescheduled) = match result {
        Ok((outcome, rescheduled)) => (outcome, rescheduled),
        Err(WorthQueryTemporalReentryDenial::Retryable(detail)) => (
            WorthQueryTemporalReentryOutcome::RetryableFailure(detail),
            None,
        ),
        Err(WorthQueryTemporalReentryDenial::ActiveSnapshotCapacityExhausted {
            maximum_active_snapshots,
        }) => (
            WorthQueryTemporalReentryOutcome::SnapshotCapacityBackpressured {
                maximum_active_snapshots,
            },
            None,
        ),
        Err(WorthQueryTemporalReentryDenial::RetentionCapacityExhausted) => (
            WorthQueryTemporalReentryOutcome::RetentionCapacityBackpressured,
            None,
        ),
        Err(WorthQueryTemporalReentryDenial::ControlStopped(cause)) => (
            WorthQueryTemporalReentryOutcome::ControlStopped(cause),
            None,
        ),
        Err(WorthQueryTemporalReentryDenial::ExecutionStopped(kind)) => (
            WorthQueryTemporalReentryOutcome::TerminalFailure(
                WorthQueryTemporalReentryDenial::execution_failure(kind),
            ),
            None,
        ),
        Err(WorthQueryTemporalReentryDenial::Terminal(failure)) => (
            WorthQueryTemporalReentryOutcome::TerminalFailure(
                WorthQueryTemporalTerminalFailure::Admission(failure),
            ),
            None,
        ),
    };
    Ok(WorthQueryTemporalReentryAttempt {
        outcome,
        rescheduled,
        continuation_identity,
        admission_canonical_work,
    })
}
