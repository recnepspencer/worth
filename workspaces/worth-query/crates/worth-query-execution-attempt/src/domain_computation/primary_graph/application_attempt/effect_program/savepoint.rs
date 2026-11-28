//! A reversible authoring scope holds one Native transaction across all nested work.
mod field_observation;
mod snapshot;

use super::{WorthQueryApplicationEffectProgramBuilder as Builder, *};
use crate::domain_computation::primary_graph::provider::invariant_execution::validation_control::ValidationRequestControl;
use snapshot::AuthoringSnapshot;
use std::collections::BTreeMap;
use worth_execution::ExecutionRequest;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_relational::facade::{
    identity::PartitionId,
    mvcc::{
        BranchBoundRelationalTransaction, RelationalBranchTransactionAdmissionDenial,
        RelationalTransactionIntent, RelationalTransactionStagingDenial, TransactionCommitError,
    },
    runtime::{RelationalAppliedCandidateReadIdentity, RelationalPinnedRead},
    transactions::{CommitConflict, SavepointId},
};

/// A failed reversible step leaves the outer action available for recovery.
#[derive(Debug)]
pub enum WorthQuerySavepointDenial {
    Attempt(WorthQueryApplicationAttemptDenial),
    ExternalEffect,
    UnsupportedCandidate,
    MutationPartitionUnavailable,
    Admission(RelationalBranchTransactionAdmissionDenial),
    Create(RelationalTransactionStagingDenial),
    Validate(TransactionCommitError),
    Settle(CommitConflict),
}

impl From<WorthQueryApplicationAttemptDenial> for WorthQuerySavepointDenial {
    fn from(cause: WorthQueryApplicationAttemptDenial) -> Self {
        Self::Attempt(cause)
    }
}

// Native custody moves from the writer to the ordinary provider preparation.
pub struct SavepointTransaction {
    pub(crate) native: BranchBoundRelationalTransaction,
    partition: PartitionId,
    pub(crate) control: ValidationRequestControl,
}

impl SavepointTransaction {
    pub const fn mutation_partition(&self) -> PartitionId {
        self.partition
    }
}

#[derive(Default)]
pub(super) struct AuthoringSavepoints {
    pub(super) transaction: Option<Box<SavepointTransaction>>,
    active: Option<SavepointId>,
    failed_cleanup: bool,
    body_current: bool,
    pub(super) creation_grants: BTreeMap<usize, Arc<()>>,
}

impl AuthoringSavepoints {
    pub(super) fn is_active(&self) -> bool {
        self.active.is_some()
    }

    pub(super) fn ensure_settled(&self) -> Result<(), WorthQueryApplicationAttemptDenial> {
        if self.is_active() || self.failed_cleanup {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::ForeignPhase,
                "unsettled candidate savepoint",
            ));
        }
        Ok(())
    }

    pub(super) fn creation_grant<'a>(
        &'a self,
        program: &'a Arc<()>,
        position: usize,
    ) -> &'a Arc<()> {
        self.creation_grants.get(&position).unwrap_or(program)
    }

    pub(super) fn body_changed(&mut self) {
        self.body_current = false;
    }
}

/// Exclusive borrow of the authoring phase. Dropping an unsettled scope
/// restores both owners. A parent cannot settle while its child is borrowed.
pub struct WorthQueryAuthoringSavepoint<'a, S, O, I, Scope> {
    builder: &'a mut Builder<S, O, I, Scope>,
    id: SavepointId,
    parent: Option<SavepointId>,
    before: Option<AuthoringSnapshot>,
}

impl<S, O, I, Scope> Builder<S, O, I, Scope> {
    #[doc(hidden)]
    pub(crate) fn begin_authoring_savepoint(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        issue_partition: &dyn Fn() -> Option<PartitionId>,
    ) -> Result<WorthQueryAuthoringSavepoint<'_, S, O, I, Scope>, WorthQuerySavepointDenial> {
        self.check_savepoint_admission()?;
        if self.savepoints.transaction.is_none() {
            self.savepoints.transaction = Some(Box::new(
                self.open_savepoint_transaction(issue_partition, execution)?,
            ));
        }
        self.stage_savepoint_body(execution)?;
        let id = self
            .savepoint_transaction_mut()
            .native
            .create_savepoint()
            .map_err(WorthQuerySavepointDenial::Create)?;
        let before = AuthoringSnapshot::capture(self);
        let parent = self.savepoints.active.replace(id);
        Ok(WorthQueryAuthoringSavepoint {
            builder: self,
            id,
            parent,
            before: Some(before),
        })
    }

    fn check_savepoint_admission(&self) -> Result<(), WorthQuerySavepointDenial> {
        let admission = &self.read_set.admission;
        admission
            .validate_current_authority()
            .map_err(WorthQueryApplicationAttemptDenial::request_authority_lost)?;
        if admission
            .allowed_graph_contract()
            .external_effect()
            .is_declared()
        {
            return Err(WorthQuerySavepointDenial::ExternalEffect);
        }
        if self.savepoints.failed_cleanup
            || self.read_set.lease.applied_projection().is_some()
            || self.read_set.signed_creation.is_some()
            || self.conditional_definition.is_some()
        {
            return Err(WorthQuerySavepointDenial::UnsupportedCandidate);
        }
        Ok(())
    }

    fn open_savepoint_transaction(
        &self,
        issue_partition: &dyn Fn() -> Option<PartitionId>,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<SavepointTransaction, WorthQuerySavepointDenial> {
        let admission = &self.read_set.admission;
        let lease = &self.read_set.lease;
        let partition =
            issue_partition().ok_or(WorthQuerySavepointDenial::MutationPartitionUnavailable)?;
        let control = ValidationRequestControl::new(
            admission.publication_request(),
            admission.admitted_at().ok(),
        );
        let native = lease
            .handle()
            .with_runtime(execution, |runtime| {
                runtime.begin_branch_transaction_with_control(
                    lease.product().relational_basis(),
                    RelationalTransactionIntent::ordinary(),
                    control.relational().clone(),
                )
            })
            .map_err(WorthQuerySavepointDenial::Admission)?;
        Ok(SavepointTransaction {
            native,
            partition,
            control,
        })
    }

    fn savepoint_transaction_mut(&mut self) -> &mut SavepointTransaction {
        self.savepoints
            .transaction
            .as_deref_mut()
            .expect("authoring scope retains the native transaction")
    }

    fn stage_savepoint_body(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<(), WorthQuerySavepointDenial> {
        if let Some(cause) = self.content_denial {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::ValueDecode(cause),
                "content authoring inside a savepoint",
            )
            .into());
        }
        if self.savepoints.body_current {
            return Ok(());
        }
        // Reuse the ordinary effect lowering. A coalesced field write can edit
        // an earlier effect in place, so Native stages one replacement body.
        let partition = self.savepoint_transaction_mut().partition;
        let batch = super::super::provider_binding::prepare_savepoint_batch(
            partition,
            &self.layout,
            &self.read_set.effect_routes,
            &self.effects,
        )?;
        let content = self.content_attachments.clone();
        self.savepoint_transaction_mut()
            .native
            .restage_ordinary_body(execution, batch, &content, execution.allocation_policy())
            .map_err(WorthQuerySavepointDenial::Validate)?;
        self.savepoints.body_current = true;
        Ok(())
    }

    pub(super) fn refuse_savepoint_effect(
        &self,
        effect: &str,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        if self.savepoints.is_active() {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
                format!("{effect} inside a reversible savepoint"),
            ));
        }
        Ok(())
    }

    pub(super) fn creation_grant(&self, position: usize) -> &Arc<()> {
        self.savepoints.creation_grant(&self.program, position)
    }

    fn inspect_savepoint_body(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        inspect: &mut dyn FnMut(&RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>),
    ) -> Result<(), WorthQuerySavepointDenial> {
        self.check_savepoint_admission()?;
        self.stage_savepoint_body(execution)?;
        let lease = &self.read_set.lease;
        let transaction = self
            .savepoints
            .transaction
            .as_deref_mut()
            .expect("staged transaction");
        lease
            .handle()
            .with_runtime(execution, |runtime| {
                runtime.with_validated_staged_read(execution, &mut transaction.native, inspect)
            })
            .map_err(WorthQuerySavepointDenial::Validate)
    }
}

impl<S, O, I, Scope> WorthQueryAuthoringSavepoint<'_, S, O, I, Scope> {
    #[doc(hidden)]
    pub fn writer(&mut self) -> &mut Builder<S, O, I, Scope> {
        self.builder
    }

    #[doc(hidden)]
    pub fn accept(
        mut self,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<(), WorthQuerySavepointDenial> {
        self.builder
            .inspect_savepoint_body(execution, &mut |_| {})?;
        self.builder
            .savepoint_transaction_mut()
            .native
            .release_savepoint(self.id)
            .map_err(WorthQuerySavepointDenial::Settle)?;
        self.before.take();
        self.builder.savepoints.active = self.parent;
        Ok(())
    }
}

impl<S, O, I, Scope> Drop for WorthQueryAuthoringSavepoint<'_, S, O, I, Scope> {
    fn drop(&mut self) {
        if let Some(before) = self.before.take() {
            if self
                .builder
                .savepoint_transaction_mut()
                .native
                .rollback_to_savepoint(self.id)
                .is_err()
            {
                self.builder.savepoints.failed_cleanup = true;
            }
            before.restore(self.builder);
            self.builder.savepoints.body_current = true;
            self.builder.savepoints.active = self.parent;
        }
    }
}
