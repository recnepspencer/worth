//! Fresh Session disclosure over original query observations and history.

use worth_execution::ExecutionAllocationPolicy;
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_operation::ApplicationSourceDisclosureBinding,
    application_query::{ApplicationQueryBinding, ApplicationQueryScopeBinding},
    application_schema::ApplicationSchema,
};
use worth_query_execution::facade::application_inspection::{
    WorthQueryApplicationInspectionDenial, WorthQueryApplicationQueryObservation,
    WorthQueryComparedApplicationInspection, WorthQueryEvaluatedApplicationInspection,
    WorthQueryInspectionSupplierEvidence, WorthQueryObservedApplicationInspection,
};
use worth_query_execution::facade::primary_graph::{
    WorthQueryAdmittedApplicationCapabilityAccess, WorthQueryApplicationCommitReceipt,
};

type QueryScope<S, B> =
    <<B as ApplicationQueryBinding<S>>::ScopeBinding as ApplicationQueryScopeBinding<S>>::Scope;
type Access<S, C, O, I> = WorthQueryAdmittedApplicationCapabilityAccess<S, C, O, I>;

use super::WorthQueryHostSession;

#[derive(Debug)]
pub enum SessionAuditDenial {
    Execution(super::WorthQueryAdvancementDenial),
    Inspection(Box<WorthQueryApplicationInspectionDenial>),
}

worth_query_admission::query_denial_report!(
    SessionAuditDenial, "query.host.audit", "The audit request could not be completed.",
    match {
        Self::Execution(cause) => (from cause),
        Self::Inspection(cause) => (from cause.as_ref()),
    }
);

pub struct SessionAudit<'call, 'home, Schema: ApplicationSchema, Program> {
    pub(crate) session: &'call WorthQueryHostSession<'home, Schema, Program>,
}

impl<'home, Schema: ApplicationSchema, Program> WorthQueryHostSession<'home, Schema, Program> {
    pub fn audit(&self) -> SessionAudit<'_, 'home, Schema, Program> {
        SessionAudit { session: self }
    }
}

impl<Schema: ApplicationSchema, Program> SessionAudit<'_, '_, Schema, Program> {
    /// Explain the supplier evidence retained by this query's original
    /// observation. Fresh disclosure is required for every inspection.
    pub fn explain_reuse<Binding: ApplicationQueryBinding<Schema>>(
        &self,
        original: &WorthQueryApplicationQueryObservation,
    ) -> Result<WorthQueryInspectionSupplierEvidence, SessionAuditDenial> {
        self.why_observed::<Binding>(original)
            .map(|report| report.evidence_availability().supplier())
    }

    /// Read the reference-only explanation for one original. The original
    /// observation carries data identity, and current access is admitted again.
    pub fn why_observed<'original, Binding: ApplicationQueryBinding<Schema>>(
        &self,
        original: &'original WorthQueryApplicationQueryObservation,
    ) -> Result<WorthQueryObservedApplicationInspection<'original>, SessionAuditDenial> {
        let scope = self.session.fresh_scope();
        let principal = self.session.call_principal();
        let lease = self
            .session
            .open_lease(&scope)
            .map_err(SessionAuditDenial::Execution)?;
        self.session
            .request_as(&principal, &scope)
            .inspect::<Binding>(original)
            .why_observed()
            .reference_only()
            .with_allocation_policy(ExecutionAllocationPolicy::Execution(&lease))
            .execute()
            .map_err(|cause| SessionAuditDenial::Inspection(Box::new(cause)))
    }

    /// Compare retained observations with the installed query's diagnostic disclosure.
    pub fn why_changed<'original, Binding, Capability, Operation, Input>(
        &self,
        before: &'original WorthQueryApplicationQueryObservation,
        after: &'original WorthQueryApplicationQueryObservation,
        diagnostic: Access<Schema, Capability, Operation, Input>,
    ) -> Result<WorthQueryComparedApplicationInspection<'original>, SessionAuditDenial>
    where
        Binding: ApplicationQueryBinding<Schema>,
        Input:
            ApplicationCapabilityRequest<Schema, Capability, Scope = QueryScope<Schema, Binding>>,
    {
        let scope = self.session.fresh_scope();
        let principal = self.session.call_principal();
        let lease = self
            .session
            .open_lease(&scope)
            .map_err(SessionAuditDenial::Execution)?;
        self.session
            .request_as(&principal, &scope)
            .inspect::<Binding>(after)
            .why_changed(before)
            .reference_only()
            .with_allocation_policy(ExecutionAllocationPolicy::Execution(&lease))
            .execute_with_diagnostic(diagnostic)
            .map_err(|cause| SessionAuditDenial::Inspection(Box::new(cause)))
    }

    /// Inspect the declared source evaluation with both diagnostic capabilities.
    pub fn evaluated_by<'original, Binding, Disclosure, QC, QO, QI, SC, SO, SI>(
        &self,
        original: &'original WorthQueryApplicationQueryObservation,
        source: &WorthQueryApplicationCommitReceipt,
        query_diagnostic: Access<Schema, QC, QO, QI>,
        source_diagnostic: Access<Schema, SC, SO, SI>,
    ) -> Result<WorthQueryEvaluatedApplicationInspection<'original>, SessionAuditDenial>
    where
        Binding: ApplicationQueryBinding<Schema>,
        Disclosure: ApplicationSourceDisclosureBinding<Schema>,
        QI: ApplicationCapabilityRequest<Schema, QC, Scope = QueryScope<Schema, Binding>>,
        SI: ApplicationCapabilityRequest<
            Schema,
            SC,
            Scope = QueryScope<Schema, Disclosure::Disclosure>,
        >,
    {
        let scope = self.session.fresh_scope();
        let principal = self.session.call_principal();
        let lease = self
            .session
            .open_lease(&scope)
            .map_err(SessionAuditDenial::Execution)?;
        self.session
            .request_as(&principal, &scope)
            .inspect::<Binding>(original)
            .why_observed()
            .evaluated_by::<Disclosure>(source)
            .reference_only()
            .with_allocation_policy(ExecutionAllocationPolicy::Execution(&lease))
            .execute_with_diagnostics(query_diagnostic, source_diagnostic)
            .map_err(|cause| SessionAuditDenial::Inspection(Box::new(cause)))
    }
}
