//! Bridge-derived intents enter the same capability-governed mutation lane as
//! ordinary Session calls. A scoped owner never keeps a Home alive.
use sha2::{Digest, Sha256};
use std::sync::{Mutex, PoisonError};
use worth_execution::ExecutionAllocationPolicy;
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_operation::{
        ApplicationCapabilityMutationBinding, ApplicationMutationBinding,
        ApplicationMutationIntent, ApplicationMutationScopeBinding,
        ApplicationMutationScopeResolution, NoApplicationMutationSource,
    },
    application_program::ApplicationProgramDefinition,
    application_schema::ApplicationSchema,
};
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationUncommitted, WorthQueryConditionalWritebackSource,
};
use worth_query_publication::facade::application_entry::{
    WorthQueryApplicationMutationOutcome as MutationOutcome,
    WorthQueryApplicationProgramMutationPreparation as Preparation,
};
use worth_runtime_bridge::facade::{
    BridgeAsyncWritebackCommitReport, BridgeConditionalWritebackReceipt, BridgeRequestKind,
    BridgeWritebackEffectIntent, BridgeWritebackError, BridgeWritebackErrorKind as WritebackKind,
    BridgeWritebackFailureClass as Failure, BridgeWritebackFeedbackContext,
    BridgeWritebackIdempotenceClass, BridgeWritebackOutcomeClass, PreparedBridgeAsyncWriteback,
    PreparedBridgeConditionalWriteback, TruthCommitIdentity, TruthWritebackAuthority,
    TruthWritebackReceipt, TruthWritebackRequest,
};

use super::{WorthQueryAutoIdempotencyKey, WorthQueryHostSession};
use crate::application_home::WorthQueryApplicationHome;

type CommitWriteback<'call> = dyn Fn(&TruthWritebackRequest) -> Result<TruthWritebackReceipt, WritebackStop>
    + Send
    + Sync
    + 'call;

enum WritebackStop {
    Rejected(Failure),
    AuthorityDenial(BridgeWritebackError),
    Uncommitted(Box<WorthQueryApplicationUncommitted>),
}

/// A refused writeback's cause, for a tap that keeps refusals.
fn writeback_refusal(
    result: &Result<TruthWritebackReceipt, WritebackStop>,
) -> Option<crate::application_home::diagnostics::RefusalFacts> {
    use crate::application_home::diagnostics::RefusalFacts as Facts;
    use crate::refusal_summary::WorthQueryRefusalCategory as Category;
    Some(match result.as_ref().err()? {
        WritebackStop::Rejected(_) => Facts::new("query.host.truth_writeback", Some(Category::Validation)),
        WritebackStop::AuthorityDenial(_) => {
            Facts::new("query.host.truth_writeback", Some(Category::PermissionDenied))
        }
        WritebackStop::Uncommitted(cause) => crate::session::write_refusal::uncommitted(cause),
    })
}

impl From<Failure> for WritebackStop {
    fn from(failure: Failure) -> Self {
        Self::Rejected(failure)
    }
}

/// A scoped Bridge truth owner bound to a Home, principal and installed action.
pub struct QueryTruthWritebackAuthority<'call, Schema: ApplicationSchema, Program> {
    home: &'call WorthQueryApplicationHome<Schema, Program>,
    commit: Box<CommitWriteback<'call>>,
    pending: Mutex<Option<Box<WorthQueryApplicationUncommitted>>>,
}

impl<Schema: ApplicationSchema, Program> TruthWritebackAuthority
    for QueryTruthWritebackAuthority<'_, Schema, Program>
{
    fn execute_writeback(
        &self,
        request: TruthWritebackRequest,
    ) -> Result<TruthWritebackReceipt, BridgeWritebackError> {
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        let failure = if pending.is_some() {
            Failure::AuthorityDenied
        } else {
            match (self.commit)(&request) {
                Ok(receipt) => return Ok(receipt),
                Err(WritebackStop::Rejected(failure)) => failure,
                Err(WritebackStop::AuthorityDenial(denial)) => return Err(denial),
                Err(WritebackStop::Uncommitted(outcome)) => {
                    *pending = Some(outcome);
                    Failure::StrategyFailed
                }
            }
        };
        Ok(TruthWritebackReceipt::new_with_failure_class(
            BridgeWritebackOutcomeClass::Rejected,
            Some(failure),
            &request,
        ))
    }
}

impl<Schema: ApplicationSchema, Program> QueryTruthWritebackAuthority<'_, Schema, Program> {
    /// Recovers the original Query outcome when publication requires settlement.
    pub fn take_uncommitted(&self) -> Option<WorthQueryApplicationUncommitted> {
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .map(|outcome| *outcome)
    }

    /// Commit a verified Query Resource result staged by its actual Bridge lane.
    pub fn writeback_resource(
        &self,
        writeback: &PreparedBridgeAsyncWriteback,
    ) -> BridgeAsyncWritebackCommitReport {
        writeback.commit(self)
    }

    /// Stage a typed patch from a computed conditional source.
    pub fn prepare_conditional(
        &self,
        source: &WorthQueryConditionalWritebackSource,
        intent: BridgeWritebackEffectIntent,
        idempotence: BridgeWritebackIdempotenceClass,
    ) -> Result<PreparedBridgeConditionalWriteback, BridgeWritebackError> {
        self.home
            .graph_runtime()
            .prepare_conditional_writeback(source, intent, idempotence)
    }

    /// Progress a staged conditional effect with its upstream feedback.
    pub fn writeback_conditional(
        &self,
        prepared: &PreparedBridgeConditionalWriteback,
        feedback: Option<&BridgeWritebackFeedbackContext>,
    ) -> Result<BridgeConditionalWritebackReceipt, BridgeWritebackError> {
        self.home
            .graph_runtime()
            .execute_conditional_writeback(prepared, feedback, self)
    }
}

impl<'home, Schema, Program> WorthQueryHostSession<'home, Schema, Program>
where
    Schema: ApplicationSchema,
    Program: ApplicationProgramDefinition<Schema>,
{
    /// Bind a derived patch to an installed capability-governed action. The
    /// mapper translates the patch into application input. The action can
    /// report an unchanged semantic result through its domain denial.
    pub fn truth_writeback_authority<'call, Intent>(
        &'call self,
        map: impl Fn(&TruthWritebackRequest) -> Option<Intent> + Send + Sync + 'call,
        semantic_noop: impl Fn(&<Intent::Binding as ApplicationMutationBinding<Schema>>::Denial) -> bool
            + Send + Sync + 'call,
    ) -> Option<QueryTruthWritebackAuthority<'call, Schema, Program>>
    where
        Intent: ApplicationMutationIntent<Schema>,
        Intent::Binding: ApplicationCapabilityMutationBinding<Schema, SourceExpectation = NoApplicationMutationSource>,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone + Send + Sync
            + ApplicationCapabilityRequest<
                Schema,
                <Intent::Binding as ApplicationCapabilityMutationBinding<Schema>>::Capability,
                Scope = <<Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope,
            >,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::IdempotencyKey: WorthQueryAutoIdempotencyKey,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<Schema, <Intent::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity>,
{
        let home = self.home()?;
        let session = self.clone();
        Some(QueryTruthWritebackAuthority {
            home,
            commit: Box::new(move |request| {
                session.observe_mutation::<Intent::Binding, _>(
                    crate::application_home::diagnostics::TransactionKind::Writeback,
                    writeback_refusal,
                    |session| session.commit_writeback(home, request, &map, &semantic_noop),
                )
            }),
            pending: Mutex::default(),
        })
    }

    fn commit_writeback<Intent>(
        &self,
        home: &WorthQueryApplicationHome<Schema, Program>,
        writeback: &TruthWritebackRequest,
        map: &impl Fn(&TruthWritebackRequest) -> Option<Intent>,
        semantic_noop: &impl Fn(&<Intent::Binding as ApplicationMutationBinding<Schema>>::Denial) -> bool,
    ) -> Result<TruthWritebackReceipt, WritebackStop>
    where
        Intent: ApplicationMutationIntent<Schema>,
        Intent::Binding: ApplicationCapabilityMutationBinding<Schema, SourceExpectation = NoApplicationMutationSource>,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone + Send + Sync
            + ApplicationCapabilityRequest<
                Schema,
                <Intent::Binding as ApplicationCapabilityMutationBinding<Schema>>::Capability,
                Scope = <<Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding as ApplicationMutationScopeBinding<Schema>>::Scope,
            >,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::IdempotencyKey: WorthQueryAutoIdempotencyKey,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<Schema, <Intent::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity>,
{
        if writeback.request_kind() != BridgeRequestKind::Authoritative {
            return Err(Failure::PreviewWritebackRejected.into());
        }
        let intent = map(writeback).ok_or(Failure::StrategyFailed)?;
        let mut seed = Sha256::new();
        seed.update(b"worth.query.bridge-writeback.v1");
        seed.update(writeback.idempotency_key().as_bytes());
        let key = <Intent::Binding as ApplicationMutationBinding<Schema>>::IdempotencyKey::derive_auto_key(seed.finalize().into(), 0);
        let scope = self.fresh_scope();
        let lease = self
            .open_lease(&scope)
            .map_err(|cause| authority_denial(WritebackKind::AuthorityDenied, cause))?;
        let allocation = ExecutionAllocationPolicy::Execution(&lease);
        let graph = home.graph_runtime();
        graph
            .with_funded_application_completion(&scope, allocation, |phase| {
                // Branch merges and promotions keep this turn through publication.
                // Hold it from source currency through the writeback's own commit.
                let _branch_turn = self.home.environments().lifecycle();
                home.with_active_branch(|main| {
                    if main != self.branch() || main != graph.current_world() {
                        return Err(Failure::PreviewWritebackRejected.into());
                    }
                    let source_admitted = graph
                        .admits_writeback_source(&phase, main, writeback)
                        .map_err(|cause| authority_denial(WritebackKind::StaleTruthBasis, cause))?;
                    if !source_admitted {
                        return Err(Failure::StaleTruthBasis.into());
                    }
                    let principal = self.call_principal();
                    let request = self.request_as(&principal, &scope);
                    let mut staged = request
                        .advanced()
                        .mutate(intent)
                        .without_source()
                        .idempotency(&key);
                    let preparation = staged
                        .prepare_capability_in_program_in_advancement(
                            &phase,
                            self.home.runtime(),
                            allocation,
                        )
                        .map_err(|cause| authority_denial(WritebackKind::AuthorityDenied, cause))?;
                    let outcome = match preparation {
                        Preparation::Settled(outcome) => outcome,
                        Preparation::Prepared(_) if writeback.is_replay_only() => {
                            return Err(Failure::IdempotenceBasisMismatch.into());
                        }
                        Preparation::Prepared(candidate) => candidate
                            .commit_report_in_advancement(&phase, allocation)
                            .into_outcome(),
                    };
                    self.settle_mutation(&phase, &outcome);
                    settle_writeback(writeback, outcome, semantic_noop, |commit| {
                        graph.record_committed_writeback_origin(commit, writeback);
                    })
                })
            })
            .map_err(|cause| authority_denial(WritebackKind::AuthorityDenied, cause))?
    }
}

fn authority_denial(
    kind: WritebackKind,
    cause: impl worth_execution::report::Reportable + Send,
) -> WritebackStop {
    WritebackStop::AuthorityDenial(BridgeWritebackError::from_authority_denial(kind, cause))
}

fn settle_writeback<Denial, Output>(
    request: &TruthWritebackRequest,
    outcome: MutationOutcome<Denial, Output>,
    semantic_noop: &impl Fn(&Denial) -> bool,
    record_origin: impl FnOnce(&worth_relational::facade::history::RelationalCommitReceipt),
) -> Result<TruthWritebackReceipt, WritebackStop> {
    let (commit, replayed) = match outcome {
        MutationOutcome::Committed { receipt, .. } => {
            record_origin(receipt.commit_reference());
            (receipt.commit_reference().commit_id, false)
        }
        MutationOutcome::AlreadyCommitted(receipt) => (receipt.commit_reference().commit_id, true),
        MutationOutcome::RecoveredCommitted(receipt) => {
            (receipt.commit_reference().commit_id, true)
        }
        MutationOutcome::DomainDenied(denial)
            if request.idempotence_class()
                == BridgeWritebackIdempotenceClass::RequireSemanticNoopSuppression
                && semantic_noop(&denial) =>
        {
            return Ok(TruthWritebackReceipt::new(
                BridgeWritebackOutcomeClass::CanonicalNoop,
                request,
            ));
        }
        MutationOutcome::IdempotencyIntentDrift => {
            return Err(Failure::IdempotenceBasisMismatch.into())
        }
        MutationOutcome::Commit(outcome) => {
            return match outcome {
                WorthQueryApplicationUncommitted::Denied(denial) => {
                    Err(authority_denial(WritebackKind::InvariantRejected, denial))
                }
                outcome => Err(WritebackStop::Uncommitted(Box::new(outcome))),
            }
        }
        MutationOutcome::Cancelled | MutationOutcome::DeadlineExceeded => {
            return Err(Failure::AuthorityDenied.into());
        }
        MutationOutcome::DomainDenied(_) => return Err(Failure::InvariantRejected.into()),
    };
    Ok(TruthWritebackReceipt::from_native_commit(
        request,
        TruthCommitIdentity::relational(commit),
        replayed,
    ))
}
