//! Bounded custody of cross-request audit continuations.

use super::*;
use std::{cell::RefCell, num::NonZeroUsize};
use worth_execution::{
    ExecutionAllocationDenial, ExecutionArray, ExecutionArrayBuilder, WorkCeilingDenial,
};
use worth_query_execution::facade::application_contribution::{
    WorthQueryAdvancementDenial, WorthQueryAdvancementPhase,
};
use worth_query_execution::facade::primary_graph::WorthQueryApplicationHistoryPageLimits;
use worth_query_publication::facade::application_entry::WorthQueryRetainedGovernedHistory;

#[derive(Debug)]
pub enum WorthQueryHistoryPaginationDenial {
    Advancement(WorthQueryAdvancementDenial),
    Execution(WorkCeilingDenial),
    Allocation(ExecutionAllocationDenial),
    History(Box<WorthQueryGovernedHistoryDenial>),
    RegistryFull,
    UnknownContinuation,
}

worth_query_admission::query_denial_report!(
    WorthQueryHistoryPaginationDenial, "query.host.history.pagination", "The retained history page could not be read.",
    match {
        Self::Advancement(cause) => (from cause),
        Self::Execution(cause) => (from cause),
        Self::Allocation(cause) => (from cause),
        Self::History(cause) => (from cause.as_ref()),
        Self::RegistryFull => (Exhausted),
        Self::UnknownContinuation => (NotFound),
    }
);

type Denial = WorthQueryHistoryPaginationDenial;
type Subject<S, H> = <H as ApplicationHistoryQueryBinding<S>>::SubjectRead;
type HistoryScope<S, H> =
    <<Subject<S, H> as ApplicationQueryBinding<S>>::ScopeBinding as ApplicationQueryScopeBinding<
        S,
    >>::Scope;
type Slot<S, H> = RefCell<Option<Entry<S, H>>>;

struct Entry<S: ApplicationSchema, H: ApplicationHistoryQueryBinding<S>> {
    reference: HistoryRefValue,
    history: WorthQueryRetainedGovernedHistory<S, H>,
}

/// Holds only history positions, with a fixed request-funded capacity. Each
/// successful page consumes its input continuation. Explicit discard or drop
/// releases the original retained basis.
pub struct WorthQueryHistoryContinuationRegistry<
    S: ApplicationSchema,
    H: ApplicationHistoryQueryBinding<S>,
> {
    slots: ExecutionArray<Slot<S, H>>,
}

impl<S: ApplicationSchema, H: ApplicationHistoryQueryBinding<S>>
    WorthQueryHistoryContinuationRegistry<S, H>
{
    /// Release one retained position without reading or widening disclosure.
    pub fn discard(&mut self, reference: HistoryRefValue) {
        if let Some(slot) = self.slots.iter().find(|slot| {
            slot.borrow()
                .as_ref()
                .is_some_and(|entry| entry.reference == reference)
        }) {
            slot.replace(None);
        }
    }

    fn slot(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        continuation: Option<HistoryRefValue>,
    ) -> Result<&Slot<S, H>, Denial> {
        let (found, _) = execution
            .run_native_with_checkpoint(|work| {
                for slot in &self.slots {
                    if work.has_accounting() {
                        work.checkpoint(1)?;
                    } else {
                        work.poll()?;
                    }
                    if slot.borrow().as_ref().map(|entry| entry.reference) == continuation {
                        return Ok(Some(slot));
                    }
                }
                Ok(None)
            })
            .map_err(Denial::Execution)?;
        found
            .map_err(WorkCeilingDenial::Stopped)
            .map_err(Denial::Execution)?
            .ok_or(match continuation {
                Some(_) => Denial::UnknownContinuation,
                None => Denial::RegistryFull,
            })
    }
}

impl<S: ApplicationSchema, P> crate::session::SessionAudit<'_, '_, S, P> {
    pub fn history_continuations<H: ApplicationHistoryQueryBinding<S>>(
        &self,
        capacity: NonZeroUsize,
    ) -> Result<WorthQueryHistoryContinuationRegistry<S, H>, Denial> {
        let scope = self.session.fresh_scope();
        self.session
            .with_funded_advancement(&scope, |phase| {
                let execution = self.history_execution(&phase)?;
                let mut backing =
                    ExecutionArrayBuilder::allocate(capacity.get(), execution.allocation_policy())
                        .map_err(Denial::Allocation)?;
                for _ in 0..capacity.get() {
                    backing
                        .push(RefCell::new(None))
                        .map_err(Denial::Allocation)?;
                }
                Ok(WorthQueryHistoryContinuationRegistry {
                    slots: backing.seal().map_err(Denial::Allocation)?,
                })
            })
            .map_err(Denial::Advancement)?
    }

    pub fn start_record_history<History, Intent, RC, RO, RI, MC, MO, MI>(
        &self,
        registry: &mut WorthQueryHistoryContinuationRegistry<S, History>,
        request: WorthQueryRecordHistoryRequest<S, Intent, RC, RO, RI, MC, MO, MI>,
    ) -> Result<WorthQueryApplicationHistoryPage, Denial>
    where
        History: ApplicationHistoryQueryBinding<S, SubjectRead = Intent::Binding>,
        Intent: ApplicationQueryIntent<S>,
        SubjectScopeBinding<S, Intent>:
            ApplicationQueryScopeResolution<S, SubjectPrincipal<S, Intent>>,
        SubjectRow<S, Intent>: WorthQueryApplicationProjection<S, SubjectQuery<S, Intent>>,
        RO: ApplicationOperationMarkerIdentity<S> + 'static,
        RO::InputBinding: ApplicationStructuredValueBinding<Value = RI>,
        RI: ApplicationCapabilityRequest<S, RC, Scope = SubjectScope<S, Intent>> + Clone + 'static,
        MO: ApplicationOperationMarkerIdentity<S> + 'static,
        MO::InputBinding: ApplicationStructuredValueBinding<Value = MI>,
        MI: ApplicationCapabilityRequest<S, MC, Scope = SubjectScope<S, Intent>> + Clone + 'static,
    {
        let WorthQueryRecordHistoryRequest {
            subject,
            read,
            metadata,
            limits,
        } = request;
        let scope = self.session.fresh_scope();
        let principal = self.session.call_principal();
        let base = self.session.request_as(&principal, &scope);
        self.session
            .with_funded_advancement(&scope, |phase| {
                let execution = self.history_execution(&phase)?;
                let slot = registry.slot(&execution, None)?;
                let mut history = base
                    .query(subject)
                    .retain_governed_history_in_advancement(&phase, &read, &metadata, limits)
                    .map_err(|cause| Denial::History(Box::new(cause)))?;
                let page = history
                    .read_page(base, &phase, &read, &metadata, limits.page, None)
                    .map_err(|cause| Denial::History(Box::new(cause)))?;
                if let Some(reference) = page.continuation() {
                    slot.replace(Some(Entry { reference, history }));
                }
                Ok(page)
            })
            .map_err(Denial::Advancement)?
    }

    pub fn continue_record_history<H, RC, RO, RI, MC, MO, MI>(
        &self,
        registry: &mut WorthQueryHistoryContinuationRegistry<S, H>,
        continuation: HistoryRefValue,
        read: &WorthQueryGovernedReadAccess<S, RC, RO, RI>,
        metadata: &WorthQueryGovernedReadAccess<S, MC, MO, MI>,
        limits: WorthQueryApplicationHistoryPageLimits,
    ) -> Result<WorthQueryApplicationHistoryPage, Denial>
    where
        H: ApplicationHistoryQueryBinding<S>,
        RO: ApplicationOperationMarkerIdentity<S> + 'static,
        RO::InputBinding: ApplicationStructuredValueBinding<Value = RI>,
        RI: ApplicationCapabilityRequest<S, RC, Scope = HistoryScope<S, H>> + Clone + 'static,
        MO: ApplicationOperationMarkerIdentity<S> + 'static,
        MO::InputBinding: ApplicationStructuredValueBinding<Value = MI>,
        MI: ApplicationCapabilityRequest<S, MC, Scope = HistoryScope<S, H>> + Clone + 'static,
    {
        let scope = self.session.fresh_scope();
        let principal = self.session.call_principal();
        let base = self.session.request_as(&principal, &scope);
        self.session
            .with_funded_advancement(&scope, |phase| {
                let execution = self.history_execution(&phase)?;
                let mut slot = registry.slot(&execution, Some(continuation))?.borrow_mut();
                let entry = slot
                    .as_mut()
                    .expect("the registry selected its matching entry");
                let page = entry
                    .history
                    .read_page(base, &phase, read, metadata, limits, Some(continuation))
                    .map_err(|cause| Denial::History(Box::new(cause)))?;
                if let Some(reference) = page.continuation() {
                    entry.reference = reference;
                } else {
                    *slot = None;
                }
                Ok(page)
            })
            .map_err(Denial::Advancement)?
    }

    fn history_execution<'phase>(
        &self,
        phase: &WorthQueryAdvancementPhase<'phase>,
    ) -> Result<worth_execution::ExecutionRequest<'phase, 'phase>, Denial> {
        phase
            .checked_execution_request_for(self.session.home.graph_runtime().product_runtime())
            .map_err(Denial::Advancement)
    }
}
