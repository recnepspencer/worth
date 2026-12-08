//! Lifetime retention and actual terminal delivery for one physical append.
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use super::super::AnchoredRecordName;
use crate::physical_runtime::anchored_publication::AcceptedMutation;
use crate::physical_runtime::{PhysicalMutationAttempt, PhysicalMutationTerminalFact};
use crate::physical_runtime::{PhysicalMutationIdentity, PhysicalMutationOutcome, RuntimeIdentity};

/// Correlation only: neither publication nor Native work authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnchoredRecordPublicationIdentity {
    pub(super) runtime: RuntimeIdentity,
    pub(super) name: AnchoredRecordName,
    pub(super) generation: u64,
    pub(super) content: [u8; 32],
}
impl AnchoredRecordPublicationIdentity {
    pub fn runtime_identity(self) -> RuntimeIdentity {
        self.runtime
    }
    pub fn name(self) -> AnchoredRecordName {
        self.name
    }
    pub fn generation(self) -> u64 {
        self.generation
    }
    pub fn content_sha256(self) -> [u8; 32] {
        self.content
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchoredRecordStepKind {
    Members { batch_index: usize },
    Anchor,
}

/// An owner's actual selection lifetime, not physical work authority.
pub trait AnchoredRecordSelectionProtection: Send + Sync + 'static {}

pub trait AnchoredRecordStepTerminalDestination: Send + Sync + 'static {
    fn record_terminal(
        &self,
        terminal: &AnchoredRecordStepTerminal,
    ) -> Result<(), AnchoredRecordStepDeliveryFailure>;
}

pub trait AnchoredRecordStepCustodyPort: Send + Sync {
    fn retain_step(
        &self,
        registration: AnchoredRecordStepRegistration,
    ) -> Result<AnchoredRecordStepRetention, AnchoredRecordStepCustodyRefusal>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchoredRecordStepCustodyRefusal {
    SelectionUnavailable,
    OwnerUnavailable,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchoredRecordStepDeliveryFailure {
    OwnerUnavailable,
    ReceiptRefused,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchoredRecordStepSettlementFailure {
    TerminalPersistence,
    ExecutionPanicked,
    TerminalSettlementPanicked,
    TerminalDelivery(AnchoredRecordStepDeliveryFailure),
    TerminalDeliveryPanicked,
    ProtectionReleasePanicked,
    WorkerUnavailable,
    UnstartedCancellationRefused(crate::physical_runtime::PhysicalPreSealCancellationDenial),
}

pub struct AnchoredRecordStepRetention {
    _protection: Box<dyn AnchoredRecordSelectionProtection>,
    destination: Arc<dyn AnchoredRecordStepTerminalDestination>,
}
impl AnchoredRecordStepRetention {
    pub fn new(
        protection: Box<dyn AnchoredRecordSelectionProtection>,
        destination: Arc<dyn AnchoredRecordStepTerminalDestination>,
    ) -> Self {
        Self {
            _protection: protection,
            destination,
        }
    }
}

/// Strong, read-only custody installed in the caller's retained pending slot.
/// It cannot submit a step, replace controls, or mint a terminal outcome.
pub struct AnchoredRecordStepRegistration {
    pub(super) step: Arc<AcceptedStep>,
}
impl AnchoredRecordStepRegistration {
    pub fn publication_identity(&self) -> AnchoredRecordPublicationIdentity {
        self.step.publication
    }
    pub fn kind(&self) -> AnchoredRecordStepKind {
        self.step.kind
    }
    pub fn mutation_identity(&self) -> PhysicalMutationIdentity {
        self.step.mutation
    }
    pub fn terminal(&self) -> Option<Arc<AnchoredRecordStepTerminal>> {
        self.step.observe_existing_terminal();
        self.step.observed_terminal()
    }
    pub fn completed_member_batches(&self) -> usize {
        self.step.completed_batches
    }
}

/// Inert owner-issued physical evidence; construction is private to Store.
pub struct AnchoredRecordStepTerminal {
    mutation: PhysicalMutationIdentity,
    outcome: PhysicalMutationOutcome,
    failure: Option<AnchoredRecordStepSettlementFailure>,
}
impl AnchoredRecordStepTerminal {
    pub fn mutation_identity(&self) -> PhysicalMutationIdentity {
        self.mutation
    }
    pub fn outcome(&self) -> &PhysicalMutationOutcome {
        &self.outcome
    }
    pub fn settlement_failure(&self) -> Option<AnchoredRecordStepSettlementFailure> {
        self.failure
    }
}

pub(in crate::physical_runtime) struct AcceptedStep {
    publication: AnchoredRecordPublicationIdentity,
    kind: AnchoredRecordStepKind,
    /// The staging ledger an anchor step also advances, if any.
    companion: Option<worth_store_physical_format::RecordAnchorName>,
    mutation: PhysicalMutationIdentity,
    completed_batches: usize,
    state: Mutex<AcceptedStepState>,
    publication_owner: Weak<super::operation::PublicationShared>,
}

pub(in crate::physical_runtime) struct ManagedStepCustody {
    step: Arc<AcceptedStep>,
    _publication: Arc<super::operation::PublicationShared>,
}
impl ManagedStepCustody {
    pub(in crate::physical_runtime) fn step(&self) -> &Arc<AcceptedStep> {
        &self.step
    }
}
struct AcceptedStepState {
    mutation: AcceptedMutation<AnchoredRecordStepTerminal>,
    retention: Option<AnchoredRecordStepRetention>,
    owner: Weak<Mutex<super::super::AnchoredRecordState>>,
}
impl AcceptedStep {
    pub(super) fn new(
        publication: AnchoredRecordPublicationIdentity,
        kind: AnchoredRecordStepKind,
        mutation: PhysicalMutationIdentity,
        completed_batches: usize,
        companion: Option<worth_store_physical_format::RecordAnchorName>,
        owner: Weak<Mutex<super::super::AnchoredRecordState>>,
        publication_owner: Weak<super::operation::PublicationShared>,
    ) -> Arc<Self> {
        Arc::new(Self {
            publication,
            kind,
            companion,
            mutation,
            completed_batches,
            publication_owner,
            state: Mutex::new(AcceptedStepState {
                mutation: AcceptedMutation::new(mutation),
                retention: None,
                owner,
            }),
        })
    }
    pub(in crate::physical_runtime) fn managed_custody(self: &Arc<Self>) -> ManagedStepCustody {
        ManagedStepCustody {
            step: self.clone(),
            _publication: self
                .publication_owner
                .upgrade()
                .expect("starting endpoint retains the exact physical publication"),
        }
    }
    pub(super) fn retain(
        self: &Arc<Self>,
        port: &dyn AnchoredRecordStepCustodyPort,
    ) -> Result<(), AnchoredRecordStepCustodyRefusal> {
        let retention = port.retain_step(AnchoredRecordStepRegistration { step: self.clone() })?;
        self.state().retention = Some(retention);
        Ok(())
    }
    pub(in crate::physical_runtime) fn bind(&self, attempt: &Arc<PhysicalMutationAttempt>) {
        self.state().mutation.bind(attempt);
    }
    pub(in crate::physical_runtime) fn preserve_fact(&self, fact: &PhysicalMutationTerminalFact) {
        self.state().mutation.fact = Some(fact.clone());
    }
    pub(in crate::physical_runtime) fn finish(
        &self,
        fact: &PhysicalMutationTerminalFact,
        failure: Option<AnchoredRecordStepSettlementFailure>,
    ) {
        let retention = {
            let mut state = self.state();
            if !state.mutation.begin_settlement(fact) {
                return;
            }
            state.retention.take()
        };
        let mut terminal = AnchoredRecordStepTerminal {
            mutation: self.mutation,
            outcome: fact.outcome(),
            failure,
        };
        let uncertain_anchor = self.kind == AnchoredRecordStepKind::Anchor
            && (failure.is_some()
                || matches!(
                    terminal.outcome(),
                    PhysicalMutationOutcome::Indeterminate(_)
                )
                || matches!(terminal.outcome(), PhysicalMutationOutcome::Completed(done)
                    if done.persisted_records().len() != 1 + usize::from(self.companion.is_some())));
        let owner = self.state().owner.upgrade();
        if uncertain_anchor && let Some(owner) = owner {
            let mut owner = owner.lock().unwrap_or_else(|p| p.into_inner());
            owner.unresolved.insert(self.publication.name.anchor());
            owner.unresolved.extend(self.companion);
        }
        if let Some(retention) = retention {
            let delivered = catch_unwind(AssertUnwindSafe(|| {
                retention.destination.record_terminal(&terminal)
            }));
            let delivery_failure = match delivered {
                Ok(Ok(())) => None,
                Ok(Err(cause)) => {
                    Some(AnchoredRecordStepSettlementFailure::TerminalDelivery(cause))
                }
                Err(_) => Some(AnchoredRecordStepSettlementFailure::TerminalDeliveryPanicked),
            };
            terminal.failure = terminal.failure.or(delivery_failure);
            // A destination panic is caught before releasing its owned guard,
            // so a release panic cannot become a double unwind of the callback.
            let released = catch_unwind(AssertUnwindSafe(|| drop(retention)));
            if released.is_err() {
                terminal.failure = terminal.failure.or(Some(
                    AnchoredRecordStepSettlementFailure::ProtectionReleasePanicked,
                ));
            }
        }
        let mut state = self.state();
        // Saved physical fact is not settled delivery. Public observation only
        // becomes terminal after both destination and protection have settled.
        state.mutation.record_terminal(Arc::new(terminal));
        state.mutation.publish_terminal();
    }
    pub(super) fn observed_terminal(&self) -> Option<Arc<AnchoredRecordStepTerminal>> {
        self.state().mutation.visible_terminal()
    }
    pub(super) fn refuse_unstarted(
        &self,
        prepared: crate::physical_runtime::PreparedPhysicalMutation,
        cause: crate::physical_runtime::PhysicalPreSealCancellationDenial,
    ) {
        let existing = prepared.observe_existing_execution().map(Arc::new);
        self.state().mutation.retain_existing(existing, Some(cause));
        // No execution uses this duplicate input. Retire its bytes and view
        // outside every owner lock; the original attempt owns its own input.
        drop(prepared);
    }
    pub(super) fn unstarted_refusal_without_attempt(
        &self,
    ) -> Option<crate::physical_runtime::PhysicalPreSealCancellationDenial> {
        let state = self.state();
        state
            .mutation
            .refusal
            .filter(|_| !state.mutation.has_existing())
    }
    fn observe_existing_terminal(&self) {
        let existing = self.state().mutation.existing_settlement();
        if let Some((existing, failure)) = existing
            && let Some(fact) = existing.terminal()
        {
            self.finish(&fact, failure);
            let retired = self.state().mutation.take_existing();
            drop(retired);
        }
    }
    pub(super) fn mutation_identity(&self) -> PhysicalMutationIdentity {
        self.mutation
    }
    pub(super) fn wait(&self) {
        let attempt = self.state().mutation.worker();
        if let Some(attempt) = attempt {
            crate::physical_runtime::PhysicalMutationHandle::new(&attempt).wait();
        }
    }
    pub(super) fn terminal(&self) -> Option<Arc<AnchoredRecordStepTerminal>> {
        self.observe_existing_terminal();
        let attempt = self.state().mutation.worker();
        if let Some(attempt) = attempt.as_ref()
            && let Some(fact) = attempt.visible_terminal_fact()
        {
            self.finish(&fact, None);
        }
        let lost = self.state().mutation.worker_lost_fact();
        if let Some(fact) = lost {
            self.finish(
                &fact,
                Some(AnchoredRecordStepSettlementFailure::WorkerUnavailable),
            );
        }
        self.observed_terminal()
    }
    pub(super) fn cancel(&self) {
        let attempt = self.state().mutation.worker();
        if let Some(attempt) = attempt {
            crate::physical_runtime::PhysicalMutationHandle::new(&attempt).request_cancellation();
        }
    }
    fn state(&self) -> MutexGuard<'_, AcceptedStepState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
