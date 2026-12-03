//! A reversible authoring scope holds one Native transaction across all nested work.
mod field_observation;
pub(super) mod undo;

use super::{WorthQueryApplicationEffectProgramBuilder as Builder, *};
use crate::domain_computation::primary_graph::provider::invariant_execution::validation_control::ValidationRequestControl;
use std::collections::BTreeMap;
use undo::AuthoringUndo;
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
    pub const fn issued_mutation_partition(&self) -> PartitionId {
        self.partition
    }
}

#[derive(Default)]
pub(super) struct AuthoringSavepoints {
    pub(super) transaction: Option<Box<SavepointTransaction>>,
    active: Option<SavepointId>,
    failed_cleanup: bool,
    body_current: bool,
    staged_effect_count: usize,
    staged_partition: Option<PartitionId>,
    revised_effects: BTreeSet<usize>,
    pub(super) undo: Vec<AuthoringUndo>,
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

    pub(super) fn effect_changed(
        &mut self,
        position: usize,
        prior: &WorthQueryApplicationRealizedEffect,
    ) {
        if self.transaction.is_none() {
            return;
        }
        if position < self.staged_effect_count {
            self.revised_effects.insert(position);
        }
        if let Some(undo) = self.undo.last_mut() {
            undo.record(position, prior);
        }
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
    settled: bool,
}

impl<S, O, I, Scope> Builder<S, O, I, Scope> {
    #[doc(hidden)]
    pub(crate) fn begin_authoring_savepoint(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        issue_partition: &dyn Fn() -> Option<PartitionId>,
    ) -> Result<WorthQueryAuthoringSavepoint<'_, S, O, I, Scope>, WorthQuerySavepointDenial> {
        self.check_savepoint_admission()?;
        if self.authoring.savepoints.transaction.is_none() {
            self.authoring.savepoints.transaction = Some(Box::new(
                self.open_savepoint_transaction(issue_partition, execution)?,
            ));
            // An empty authored body is already the Native transaction's body.
            self.authoring.savepoints.body_current =
                self.authoring.effects.is_empty() && self.authoring.content_attachments.is_empty();
        }
        self.stage_savepoint_body(execution)?;
        let id = self
            .savepoint_transaction_mut()
            .native
            .create_savepoint()
            .map_err(WorthQuerySavepointDenial::Create)?;
        let undo = AuthoringUndo::open(self);
        self.authoring.savepoints.undo.push(undo);
        let parent = self.authoring.savepoints.active.replace(id);
        Ok(WorthQueryAuthoringSavepoint {
            builder: self,
            id,
            parent,
            settled: false,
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
        if self.authoring.savepoints.failed_cleanup
            || self.read_set.lease.applied_projection().is_some()
            || self.read_set.signed_creation.is_some()
            || self.authoring.conditional_definition.is_some()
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
            admission.application_time().ok(),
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
        self.authoring
            .savepoints
            .transaction
            .as_deref_mut()
            .expect("authoring scope retains the native transaction")
    }

    fn stage_savepoint_body(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<(), WorthQuerySavepointDenial> {
        if let Some(cause) = self.authoring.content_denial {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::ValueDecode(cause),
                "content authoring inside a savepoint",
            )
            .into());
        }
        if self.authoring.savepoints.body_current {
            return Ok(());
        }
        self.stage_ordinary_edits(execution)?;
        self.authoring.savepoints.body_current = true;
        Ok(())
    }

    fn stage_ordinary_edits(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<(), WorthQuerySavepointDenial> {
        use super::super::provider_binding::{
            application_mutation_partition, prepare_savepoint_batch, prepare_savepoint_edits,
        };
        let default_partition = self.savepoint_transaction_mut().partition;
        let partition =
            application_mutation_partition(default_partition, self.authoring.creation_partition);
        let content = &self.authoring.content_attachments;
        let layout = &self.authoring.layout;
        let contracts = |entity: &str, aspect: &worth_foundational::facade::AspectKey| {
            layout.aspect_binding(entity, aspect)
        };
        let transaction = self
            .authoring
            .savepoints
            .transaction
            .as_deref_mut()
            .expect("authoring transaction");
        let suffix_has_emission = self.authoring.effects
            [self.authoring.savepoints.staged_effect_count..]
            .iter()
            .any(|effect| matches!(effect, WorthQueryApplicationRealizedEffect::Emit(_)));
        let edited = if !suffix_has_emission
            && self.authoring.savepoints.staged_partition == Some(partition)
        {
            let (revised, suffix) = prepare_savepoint_edits::lower(
                partition,
                &contracts,
                &self.read_set.core.effect_routes,
                &self.authoring.effects,
                &self.authoring.savepoints.revised_effects,
                self.authoring.savepoints.staged_effect_count,
            )?;
            transaction
                .native
                .edit_ordinary_authoring_body(
                    execution,
                    revised,
                    suffix,
                    content,
                    execution.allocation_policy(),
                )
                .map_err(WorthQuerySavepointDenial::Validate)?
        } else {
            false
        };
        if !edited {
            let batch = prepare_savepoint_batch(
                default_partition,
                &contracts,
                &self.read_set.core.effect_routes,
                &self.authoring.effects,
            )?;
            let one_intent_per_effect = batch.intents.len() == self.authoring.effects.len();
            transaction
                .native
                .restage_ordinary_body(execution, batch, content, execution.allocation_policy())
                .map_err(WorthQuerySavepointDenial::Validate)?;
            self.authoring.savepoints.staged_partition = one_intent_per_effect.then_some(partition);
        }
        self.authoring.savepoints.staged_effect_count = self.authoring.effects.len();
        self.authoring.savepoints.revised_effects.clear();
        Ok(())
    }

    pub(super) fn refuse_savepoint_effect(
        &self,
        effect: &str,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        if self.authoring.savepoints.is_active() {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
                format!("{effect} inside a reversible savepoint"),
            ));
        }
        Ok(())
    }

    pub(super) fn creation_grant(&self, position: usize) -> &Arc<()> {
        self.authoring
            .savepoints
            .creation_grant(&self.authoring.program, position)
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
            .authoring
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
        self.settled = true;
        let undo = self
            .builder
            .authoring
            .savepoints
            .undo
            .pop()
            .expect("active authoring undo");
        if let Some(parent) = self.builder.authoring.savepoints.undo.last_mut() {
            parent.adopt(undo);
        }
        self.builder.authoring.savepoints.active = self.parent;
        Ok(())
    }
}

impl<S, O, I, Scope> Drop for WorthQueryAuthoringSavepoint<'_, S, O, I, Scope> {
    fn drop(&mut self) {
        if !self.settled {
            if self
                .builder
                .savepoint_transaction_mut()
                .native
                .rollback_to_savepoint(self.id)
                .is_err()
            {
                self.builder.authoring.savepoints.failed_cleanup = true;
            }
            let undo = self
                .builder
                .authoring
                .savepoints
                .undo
                .pop()
                .expect("active authoring undo");
            undo.restore(self.builder);
            self.builder.authoring.savepoints.revised_effects.clear();
            self.builder.authoring.savepoints.body_current = true;
            self.builder.authoring.savepoints.active = self.parent;
        }
    }
}
