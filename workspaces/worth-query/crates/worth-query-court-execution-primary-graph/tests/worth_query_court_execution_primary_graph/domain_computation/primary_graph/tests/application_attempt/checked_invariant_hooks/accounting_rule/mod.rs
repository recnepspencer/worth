//! An authored application rule's bounded work, exercised through native hooks.
use crate::domain_computation::primary_graph::tests::application_attempt::checked_invariant_hooks::*;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use worth_query_admission::facade::authenticated_principal::WorthQueryCancellationSource;
use worth_query_declaration::facade::application_schema::*;
use worth_query_execution::facade::application_invariants::WorthQueryApplicationInvariantContext;
use worth_query_execution::facade::application_invariants::WorthQueryApplicationInvariantError;
use worth_query_execution::facade::application_invariants::WorthQueryApplicationInvariantRule;
use worth_query_execution::facade::application_invariants::WorthQueryApplicationInvariantScopePlanner;
use worth_query_execution::facade::application_invariants::WorthQueryApplicationInvariantVerdict;

pub const PREPARATION_UNITS: u64 = 3;
pub const EVALUATION_UNITS: u64 = 5;

pub struct HookAccounting;
impl ApplicationInvariantMarkerIdentity<HookSchema> for HookAccounting {
    const IDENTIFIER: &'static str = "HookAccounting";
    const MAJOR: u16 = 1;
    const MINOR: u16 = 0;
}

pub fn definition() -> ApplicationInvariantDefinition<HookSchema, HookAccounting> {
    ApplicationInvariantDefinition::new(
        HookAccounting::reference(),
        ApplicationInvariantExecutionPoint::CommitBoundary,
        RelationalInvariantWorkBudget::new(Some(std::num::NonZeroU64::new(1024).unwrap())),
        ApplicationInvariantOperationalContract::new(
            ApplicationInvariantEnforcement::BlockCommit,
            [ApplicationInvariantGroup::SchemaCompliance],
            [ApplicationInvariantScopeTarget::Entity(
                "Account".to_owned(),
            )],
            [ApplicationInvariantScopeTarget::Entity(
                "Account".to_owned(),
            )],
            "primary-relational-provider",
            ApplicationInvariantCostPosture::Touched,
        ),
    )
}

#[derive(Clone, Default)]
pub struct Contacts {
    pub armed: Arc<AtomicBool>,
    pub ordinary: Arc<AtomicUsize>,
    pub preparation: Arc<AtomicUsize>,
    pub evaluation: Arc<AtomicUsize>,
    pub visits: Arc<AtomicUsize>,
}
impl Contacts {
    pub fn snapshot(&self) -> [usize; 4] {
        [
            &self.ordinary,
            &self.preparation,
            &self.evaluation,
            &self.visits,
        ]
        .map(|counter| counter.load(Ordering::SeqCst))
    }
}

pub struct AccountingRule<const CHECKED: bool> {
    pub work: bool,
    pub cancellation: Option<WorthQueryCancellationSource>,
    pub contacts: Contacts,
}
impl<const CHECKED: bool> WorthQueryApplicationInvariantRule<HookSchema>
    for AccountingRule<CHECKED>
{
    type Refusal = ();
    type RefusalBinding =
        worth_query_execution::facade::application_invariants::WorthQueryEmptyInvariantRefusal;
    type Scope = ();
    const USES_LEASE_BUDGET: bool = CHECKED;
    fn prepare_scope(
        &self,
        planner: &mut WorthQueryApplicationInvariantScopePlanner<'_, '_, HookSchema>,
    ) -> Result<(), WorthQueryApplicationInvariantError> {
        if !CHECKED {
            self.contacts.ordinary.fetch_add(1, Ordering::SeqCst);
            for _ in 0..if self.work { PREPARATION_UNITS } else { 0 } {
                self.contacts.visits.fetch_add(1, Ordering::SeqCst);
            }
            return Ok(());
        }
        let budget = planner.lease_budget();
        self.contacts.preparation.fetch_add(1, Ordering::SeqCst);
        if !budget.checkpoint(0) {
            return Err(WorthQueryApplicationInvariantError::Stopped);
        }
        if self.contacts.armed.load(Ordering::SeqCst)
            && let Some(source) = &self.cancellation
        {
            source.cancel();
        }
        if !budget.checkpoint(0) {
            return Err(WorthQueryApplicationInvariantError::Stopped);
        }
        for _ in 0..if self.work { PREPARATION_UNITS } else { 0 } {
            if !budget.checkpoint(1) {
                return Err(WorthQueryApplicationInvariantError::Stopped);
            }
            self.contacts.visits.fetch_add(1, Ordering::SeqCst);
        }
        Ok(())
    }
    fn evaluate(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, HookSchema>,
        _: &(),
    ) -> Result<WorthQueryApplicationInvariantVerdict<()>, WorthQueryApplicationInvariantError>
    {
        if !CHECKED {
            self.contacts.ordinary.fetch_add(1, Ordering::SeqCst);
            for _ in 0..if self.work { EVALUATION_UNITS } else { 0 } {
                self.contacts.visits.fetch_add(1, Ordering::SeqCst);
            }
            return Ok(WorthQueryApplicationInvariantVerdict::Pass);
        }
        let budget = context.lease_budget();
        self.contacts.evaluation.fetch_add(1, Ordering::SeqCst);
        if !budget.checkpoint(0) {
            return Err(WorthQueryApplicationInvariantError::Stopped);
        }
        for _ in 0..if self.work { EVALUATION_UNITS } else { 0 } {
            if !budget.checkpoint(1) {
                return Err(WorthQueryApplicationInvariantError::Stopped);
            }
            self.contacts.visits.fetch_add(1, Ordering::SeqCst);
        }
        Ok(WorthQueryApplicationInvariantVerdict::Pass)
    }
}
