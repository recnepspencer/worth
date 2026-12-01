//! Judging a merge's records by the target's rules, and publishing them once.
use worth_execution::ExecutionRequest;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductPublicationBindingInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::branch::AdmittedRelationalBranchBasis;
use worth_relational::facade::mvcc::{RelationalTransactionIntent, ValidatedRelationalProposal};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::transactions::{
    CommitExecutionDenialKind, ConflictClass, InvariantViolationFields, TransactionCommitError,
    WorkerIntentBatch,
};
use worth_runtime_world::facade::WorldOpenAttemptRefusal;

use super::conflict::{
    WorthQueryConflictKind, WorthQueryConflictSubject, WorthQueryMergeConflict,
    WorthQueryViolatedRule,
};
use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::execution_runtime::product_world::publication_denial::{
    WorthQueryProductPublicationDenial as PublicationDenial,
    WorthQueryProductPublicationOutcome as PublicationOutcome,
};
use crate::domain_computation::execution_runtime::product_world::WorthQueryProductPublicationBinding;
use crate::domain_computation::primary_graph::application_contribution::advancement_denial;
use crate::domain_computation::primary_graph::product_operation::generated_materialization::durable_publication::{
    advance_open, prepare_and_execute_opened, OpenedAttempt,
};
use crate::domain_computation::primary_graph::product_operation::program_adoption::publication::preparation::{
    prepare_ordinary_without_signal, query_home_binding,
};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;

/// Why the target's rules do not hold the merged records.
pub(super) enum JudgedMerge {
    Admitted(ValidatedRelationalProposal),
    Violates(WorthQueryMergeConflict),
}

/// Judge the merged records by every rule a commit on the target meets.
pub(super) fn judge(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    target: &AdmittedRelationalBranchBasis,
    batch: Option<WorkerIntentBatch>,
    naming: Option<worth_relational::facade::lineage::CommitNamingPlan>,
) -> Result<JudgedMerge, Denial> {
    let mut transaction = runtime
        .begin_branch_transaction(target, RelationalTransactionIntent::carrying_identities())
        .map_err(|_| Denial::Moved)?;
    if let Some(batch) = batch {
        transaction
            .push_batch(batch, execution.allocation_policy())
            .map_err(|_| Denial::NotAdmissible)?;
    }
    if let Some(naming) = naming {
        transaction.attach_naming_plan(naming);
    }
    match runtime.validate_branch_transaction(execution, transaction) {
        Ok(proposal) => Ok(JudgedMerge::Admitted(proposal)),
        Err(error) => refusal(error).map(JudgedMerge::Violates),
    }
}

fn refusal(error: TransactionCommitError) -> Result<WorthQueryMergeConflict, Denial> {
    let rule = match &error {
        TransactionCommitError::Conflict { error, .. } => match &error.class {
            ConflictClass::InvariantViolation { fields, .. } => match fields {
                InvariantViolationFields::CustomInvariantViolation { identity, .. } => {
                    Some(WorthQueryViolatedRule::Declared(identity.clone()))
                }
                InvariantViolationFields::None
                | InvariantViolationFields::MergedIntentLimit { .. }
                | InvariantViolationFields::SidecarConsistency { .. } => None,
                _ => Some(WorthQueryViolatedRule::Schema),
            },
            ConflictClass::OwnedKeyCollision { .. }
            | ConflictClass::DeletionRestricted { .. }
            | ConflictClass::DuplicateRelationIdentity { .. } => {
                Some(WorthQueryViolatedRule::Schema)
            }
            _ => None,
        },
        TransactionCommitError::Execution { denial, .. } => {
            let CommitExecutionDenialKind::Cause(cause) = denial.kind;
            return Err(Denial::Read(cause));
        }
        _ => None,
    };
    rule.map(|rule| {
        WorthQueryMergeConflict::new(
            WorthQueryConflictSubject::Invariant { rule },
            WorthQueryConflictKind::PostMergeInvariant,
        )
    })
    .ok_or(Denial::NotAdmissible)
}

/// Publish the judged records as one commit of the target with two parents,
/// and return the target's new revision.
pub(super) fn publish<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    binding: &WorthQueryProductPublicationBinding,
    proposal: ValidatedRelationalProposal,
    scope: &WorthQueryRequestScope,
    execution: ExecutionRequest<'_, '_>,
) -> Result<u64, Denial> {
    let graph = application.inner.runtime.primary_provider_ref();
    let graph = graph.graph_ref();
    let outcome = if query_home_binding(binding).map_err(open_refusal)?.is_none() {
        let candidate = graph
            .with_runtime(&execution, |runtime| {
                runtime.prepare_validated_proposal(&execution, proposal)
            })
            .map_err(|_| Denial::NotAdmissible)?;
        binding
            .prepare_relational_candidate(candidate, scope, false)
            .map_err(publication_refusal)?
            .execute(execution)
            .map_err(publication_refusal)?
    } else {
        let control = binding.request_control(scope).ok_or_else(clock_mismatch)?;
        let pending =
            prepare_ordinary_without_signal(binding, &control, &execution).map_err(open_refusal)?;
        match advance_open(pending, binding, scope, &execution).map_err(open_refusal)? {
            OpenedAttempt::Retained(_) => return Err(Denial::Unsettled),
            OpenedAttempt::Opened(opened) => match prepare_and_execute_opened(
                application,
                binding,
                opened,
                &control,
                scope,
                execution,
                proposal,
                |_| (),
            ) {
                Ok((outcome, ())) | Err((outcome, _)) => outcome,
            },
        }
    };
    match outcome {
        PublicationOutcome::Performed(performed) => Ok(performed
            .consume()
            .new_product_head()
            .reference_generation()
            .get()),
        PublicationOutcome::ProductUnpublished(_) => Err(Denial::Unsettled),
    }
}

fn clock_mismatch() -> Denial {
    use crate::domain_computation::primary_graph::{
        WorthQueryAdvancementDenial as Advancement,
        WorthQueryManagedComputationResourceDenial as Resource,
    };
    Denial::Advancement(Advancement::Resource(Resource::ForeignAdmissionClock))
}

fn publication_refusal(
    denial: PublicationDenial<worth_runtime_world::facade::NoEffectCompositePublication>,
) -> Denial {
    match denial {
        PublicationDenial::ClockMismatch => clock_mismatch(),
        PublicationDenial::Stopped(stop) => Denial::Advancement(advancement_denial(stop)),
        PublicationDenial::Refused(no_effect) => no_effect.cause().clone().into(),
    }
}

fn open_refusal(refusal: WorldOpenAttemptRefusal) -> Denial {
    match refusal {
        WorldOpenAttemptRefusal::Reservation(no_effect) => no_effect.cause().clone().into(),
        WorldOpenAttemptRefusal::Durable(
            worth_runtime_world::facade::WorldDurableMediumDenial::Request(stop),
        ) => Denial::Advancement(advancement_denial(stop)),
        _ => Denial::Unsettled,
    }
}
