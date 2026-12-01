//! Judging a merge's records by the target's rules, and publishing them once.
use worth_execution::ExecutionRequest;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_attempt::facade::ports::{
    PredicatePreparationFactoryPort, PredicatePreparationOwner,
};
use worth_query_execution_attempt::facade::domain_computation::primary_graph::provider::application_attempt_state::commit_preparation::relational_commit::commit_execution::managed_views;
use worth_query_execution_lineage::facade::ports::CommittedProductPublicationInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductPublicationBindingInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::branch::AdmittedRelationalBranchBasis;
use worth_relational::facade::mvcc::{RelationalTransactionIntent, ValidatedRelationalProposal};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::transactions::{
    CommitExecutionDenialKind, ConflictClass, CreateIntent, EntityMutationIntent,
    InvariantViolationFields, MutationIntent, TransactionCommitError, WorkerIntentBatch,
};
use worth_runtime_bridge::facade::BridgeLivePublicationWakes;
use worth_runtime_world::facade::WorldOpenAttemptRefusal;

use super::conflict::{
    WorthQueryConflictKind, WorthQueryConflictSubject, WorthQueryMergeConflict,
    WorthQueryViolatedRule,
};
use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::application_attempt::WorthQueryAdmittedApplicationEmissionBatch;
use crate::domain_computation::primary_graph::WorthQueryCommittedProductPublication;
use crate::domain_computation::execution_runtime::product_world::publication_denial::{
    WorthQueryProductPublicationDenial as PublicationDenial,
    WorthQueryProductPublicationOutcome as PublicationOutcome,
};
use crate::domain_computation::execution_runtime::product_world::{
    WorthQueryProductPublicationBinding, WorthQueryReservedProductPublicationReceipt,
};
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

pub(super) struct PreparedMerge {
    proposal: ValidatedRelationalProposal,
    predicate: Option<PredicatePreparationOwner>,
}

impl PreparedMerge {
    pub(super) fn new(proposal: ValidatedRelationalProposal) -> Self {
        Self {
            proposal,
            predicate: None,
        }
    }

    pub(super) fn retain_predicate(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        factory: Box<dyn PredicatePreparationFactoryPort>,
    ) -> Result<(), Denial> {
        let accepted = self
            .proposal
            .managed_source_preparation_metadata()
            .ok_or(Denial::NotAdmissible)?;
        self.predicate = Some(factory.promote(execution, accepted).map_err(|cause| {
            use worth_relational::facade::runtime::{
                DerivedRelationReadDenial, ManagedIndexSourcePreparationDenial,
            };
            match cause {
                ManagedIndexSourcePreparationDenial::Source(
                    DerivedRelationReadDenial::Request(cause),
                ) => Denial::Read(cause),
                _ => Denial::NotAdmissible,
            }
        })?);
        Ok(())
    }
}

/// Judge the merged records by every rule a commit on the target meets.
pub(super) fn judge(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    (target, source): (
        &AdmittedRelationalBranchBasis,
        &AdmittedRelationalBranchBasis,
    ),
    batch: Option<WorkerIntentBatch>,
    naming: Option<worth_relational::facade::lineage::CommitNamingPlan>,
    factory: Option<&dyn PredicatePreparationFactoryPort>,
) -> Result<JudgedMerge, Denial> {
    let mut transaction = runtime
        .begin_branch_transaction(target, RelationalTransactionIntent::carrying_identities())
        .map_err(|_| Denial::Moved)?;
    if let Some(batch) = batch {
        transaction
            .carry_referenced_content(execution, source, content_references(&batch))
            .map_err(Denial::Content)?;
        transaction
            .push_batch(batch, execution.allocation_policy())
            .map_err(|_| Denial::NotAdmissible)?;
    }
    if let Some(naming) = naming {
        transaction.attach_naming_plan(naming);
    }
    let result = match factory {
        Some(factory) => runtime.validate_branch_transaction_with_source_context(
            execution,
            transaction,
            factory.as_context_factory(),
        ),
        None => runtime.validate_branch_transaction(execution, transaction),
    };
    match result {
        Ok(proposal) => Ok(JudgedMerge::Admitted(proposal)),
        Err(error) => refusal(error).map(JudgedMerge::Violates),
    }
}

fn content_references(
    batch: &WorkerIntentBatch,
) -> impl Iterator<Item = worth_foundational::facade::ContentRefId> + '_ {
    batch
        .intents
        .iter()
        .filter_map(|intent| match intent {
            MutationIntent::Create(CreateIntent::Entity(spec)) => Some(&spec.fields),
            MutationIntent::Create(CreateIntent::Relation(spec)) => Some(&spec.fields),
            MutationIntent::Entity(EntityMutationIntent::UpdateFields(update)) => {
                Some(&update.fields.field_sets)
            }
            _ => None,
        })
        .flat_map(|patch| patch.iter())
        .filter_map(|(_, value)| match value {
            worth_foundational::facade::AspectValue::ContentRef(identity) => Some(*identity),
            _ => None,
        })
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
    prepared: PreparedMerge,
    scope: &WorthQueryRequestScope,
    execution: ExecutionRequest<'_, '_>,
) -> Result<(u64, BridgeLivePublicationWakes), Denial> {
    let provider = application.inner.runtime.primary_provider_ref();
    let before = binding.observation();
    let delivery = provider.reserve_application_commit_causality(&execution, before)?;
    let PreparedMerge {
        proposal,
        predicate,
    } = prepared;
    let reserve_receipt = |handle| {
        WorthQueryReservedProductPublicationReceipt::new(
            binding.root_identity(),
            handle,
            true,
            false,
            false,
        )
    };
    let prepare_views =
        |candidate: &_| managed_views::prepare(&execution, provider, binding, candidate);
    let (outcome, receipt, views) = if query_home_binding(binding).map_err(open_refusal)?.is_none()
    {
        let graph = provider.graph_ref();
        let candidate = graph
            .with_runtime(&execution, |runtime| {
                runtime.prepare_validated_proposal(&execution, proposal)
            })
            .map_err(|_| Denial::NotAdmissible)?;
        let views = prepare_views(&candidate);
        let ready = binding
            .prepare_relational_candidate(candidate, scope, true)
            .map_err(publication_refusal)?;
        let receipt = reserve_receipt(ready.unpublished_recovery_handle());
        (
            ready.execute(execution).map_err(publication_refusal)?,
            receipt,
            views,
        )
    } else {
        let control = binding.request_control(scope).ok_or_else(clock_mismatch)?;
        let pending =
            prepare_ordinary_without_signal(binding, &control, &execution).map_err(open_refusal)?;
        match advance_open(pending, binding, scope, &execution).map_err(open_refusal)? {
            OpenedAttempt::Retained(_) => return Err(Denial::Unsettled),
            OpenedAttempt::Opened(opened) => {
                let receipt = reserve_receipt(opened.unpublished_recovery_handle());
                let (outcome, views) = match prepare_and_execute_opened(
                    application,
                    binding,
                    opened,
                    &control,
                    scope,
                    execution,
                    proposal,
                    prepare_views,
                ) {
                    Ok((outcome, views)) => (
                        outcome.map_err(|no_effect| {
                            publication_refusal(PublicationDenial::Refused(no_effect))
                        })?,
                        views,
                    ),
                    Err((outcome, views)) => (outcome, views.flatten()),
                };
                (outcome, receipt, views)
            }
        }
    };
    match outcome {
        PublicationOutcome::Performed(performed) => {
            let performed = performed.consume();
            let revision = performed.new_product_head().reference_generation().get();
            let receipt = receipt.fill(performed, None);
            if let Some(views) = views {
                let movement = receipt.publication();
                views.apply(
                    movement.component_results().relational_commit_result(),
                    movement.commit().basis().relational_basis(),
                    &receipt,
                );
            }
            let publication = WorthQueryCommittedProductPublication::from_receipt(receipt);
            let notices = predicate
                .as_ref()
                .map(|owner| owner.publication_for(before, &publication));
            let emissions = WorthQueryAdmittedApplicationEmissionBatch::admit(Vec::new())
                .expect("a branch transfer emits no effects");
            let (_, wakes) = provider.enqueue_application_commit_causality(
                delivery,
                publication,
                emissions,
                notices,
            );
            Ok((revision, wakes))
        }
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
