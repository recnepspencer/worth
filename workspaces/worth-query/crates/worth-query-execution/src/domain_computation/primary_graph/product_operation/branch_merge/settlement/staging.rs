//! Staging and validating a settlement transaction before publication.
use worth_execution::ExecutionRequest;
use worth_foundational::facade::CanonicalTimestamp;
use worth_query_execution_attempt::facade::ports::PredicatePreparationFactoryPort;
use worth_relational::facade::branch::AdmittedRelationalBranchBasis;
use worth_relational::facade::mvcc::{
    BranchBoundRelationalTransaction, RelationalInstalledApplicationPublicationAuthority,
};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::transactions::{
    CommitExecutionDenialKind, ConflictClass, CreateIntent, EntityMutationIntent,
    InvariantViolationFields, MutationIntent, TransactionCommitError, WorkerIntentBatch,
};

use super::super::conflict::{
    WorthQueryConflictKind, WorthQueryConflictSubject, WorthQueryMergeConflict,
    WorthQueryViolatedRule,
};
use super::super::WorthQueryBranchMergeDenial as Denial;
use super::{ChangeContent, JudgedMerge};

/// Stage the merged records as a branch-bound transaction admitted as a
/// branch settlement when the target's own operations would be now.
pub(in super::super) fn stage_transaction(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    (target, content): (&AdmittedRelationalBranchBasis, ChangeContent<'_>),
    (batch, naming): (
        Option<WorkerIntentBatch>,
        Option<worth_relational::facade::lineage::CommitNamingPlan>,
    ),
    admission: SettlementJudgment<'_>,
) -> Result<BranchBoundRelationalTransaction, Denial> {
    let mut transaction = runtime
        .begin_branch_settlement_transaction(
            target,
            admission.installed,
            admission.proof,
            admission.admitted_at,
        )
        .map_err(|_| Denial::Moved)?;
    if let Some(batch) = batch {
        let references = content_references(&batch);
        match content {
            ChangeContent::Retained(source) => {
                transaction.carry_referenced_content(execution, source, references)
            }
            ChangeContent::Transported(records) => {
                transaction.carry_transported_content(execution, records, references)
            }
        }
        .map_err(Denial::Content)?;
        transaction
            .push_batch(batch, execution.allocation_policy())
            .map_err(|_| Denial::NotAdmissible)?;
    }
    if let Some(naming) = naming {
        transaction.attach_naming_plan(naming);
    }
    Ok(transaction)
}

/// Validate a staged settlement transaction against the target's rules.
pub(in super::super) fn validate_transaction(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    transaction: BranchBoundRelationalTransaction,
    factory: Option<&dyn PredicatePreparationFactoryPort>,
) -> Result<JudgedMerge, Denial> {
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
        Err(error) => refusal(&error).map(JudgedMerge::Violates),
    }
}

/// Judge the merged records by every rule a commit on the target meets.
pub(in super::super) fn judge(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    basis: (&AdmittedRelationalBranchBasis, ChangeContent<'_>),
    staged: (
        Option<WorkerIntentBatch>,
        Option<worth_relational::facade::lineage::CommitNamingPlan>,
    ),
    admission: SettlementJudgment<'_>,
    factory: Option<&dyn PredicatePreparationFactoryPort>,
) -> Result<JudgedMerge, Denial> {
    let transaction = stage_transaction(runtime, execution, basis, staged, admission)?;
    validate_transaction(runtime, execution, transaction, factory)
}

pub(in super::super) struct SettlementJudgment<'a> {
    pub(in super::super) installed: &'a RelationalInstalledApplicationPublicationAuthority,
    pub(in super::super) proof: worth_proof::AdmittedBranchSettlement,
    pub(in super::super) admitted_at: CanonicalTimestamp,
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

pub(in super::super) fn refusal(
    error: &TransactionCommitError,
) -> Result<WorthQueryMergeConflict, Denial> {
    let rule = match error {
        TransactionCommitError::Conflict { error, .. } => match &error.class {
            ConflictClass::InvariantViolation { fields, .. } => match fields {
                InvariantViolationFields::CustomInvariantViolation { identity, .. } => {
                    Some(WorthQueryViolatedRule::Declared(identity.clone()))
                }
                InvariantViolationFields::Acyclicity { .. } => {
                    Some(WorthQueryViolatedRule::AcyclicityViolation)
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
