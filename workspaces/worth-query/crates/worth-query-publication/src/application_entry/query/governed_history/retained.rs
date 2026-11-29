//! Retain an exact history position across independently authorized requests.

use super::*;
use crate::application_entry::WorthQueryApplicationReadObservation;
use worth_query_execution::facade::{
    primary_graph::{
        WorthQueryApplicationHistoryCursor, WorthQueryCapturedApplicationHistorySubjects,
    },
    product::WorthQueryProductBranch,
};

type Denial = WorthQueryGovernedHistoryDenial;
type Subject<S, H> = <H as ApplicationHistoryQueryBinding<S>>::SubjectRead;
type HistoryScope<S, H> =
    <<Subject<S, H> as ApplicationQueryBinding<S>>::ScopeBinding as ApplicationQueryScopeBinding<
        S,
    >>::Scope;

pub(super) struct OpenHistory<'application, 'principal, 'scope, S, H>
where
    S: ApplicationSchema,
    H: ApplicationHistoryQueryBinding<S>,
{
    pub(super) reader: HistoryReader<'application, 'principal, 'scope, S>,
    pub(super) binding: WorthQueryInstalledApplicationHistoryQuery<S, H>,
    pub(super) truth: WorthQuerySelectedProductOperation<'application, S>,
    pub(super) pages: HistoryPages<S, H>,
}

pub struct WorthQueryRetainedGovernedHistory<
    S: ApplicationSchema,
    H: ApplicationHistoryQueryBinding<S>,
> {
    branch: WorthQueryProductBranch,
    basis: WorthQueryApplicationReadObservation,
    pages: HistoryPages<S, H>,
}

pub(super) struct HistoryPages<S: ApplicationSchema, H: ApplicationHistoryQueryBinding<S>> {
    subjects: WorthQueryCapturedApplicationHistorySubjects<S, H>,
    cursor: WorthQueryApplicationHistoryCursor<S, H>,
}

impl<S: ApplicationSchema, H: ApplicationHistoryQueryBinding<S>>
    WorthQueryRetainedGovernedHistory<S, H>
{
    /// Continue only after both fresh grants have been admitted. A refused read
    /// preserves the original position.
    pub fn read_page<RC, RO, RI, MC, MO, MI>(
        &mut self,
        request: WorthQueryApplicationRequest<'_, '_, '_, S>,
        phase: &AdvancementPhase<'_>,
        read: &WorthQueryGovernedReadAccess<S, RC, RO, RI>,
        metadata: &WorthQueryGovernedReadAccess<S, MC, MO, MI>,
        limits: WorthQueryApplicationHistoryPageLimits,
        continuation: Option<HistoryRefValue>,
    ) -> Result<WorthQueryApplicationHistoryPage, Denial>
    where
        RO: ApplicationOperationMarkerIdentity<S> + 'static,
        RO::InputBinding: ApplicationStructuredValueBinding<Value = RI>,
        RI: ApplicationCapabilityRequest<S, RC, Scope = HistoryScope<S, H>> + Clone + 'static,
        MO: ApplicationOperationMarkerIdentity<S> + 'static,
        MO::InputBinding: ApplicationStructuredValueBinding<Value = MI>,
        MI: ApplicationCapabilityRequest<S, MC, Scope = HistoryScope<S, H>> + Clone + 'static,
    {
        if request.branch != self.branch {
            return Err(Denial::History(
                WorthQueryApplicationHistoryDenial::InvalidContinuation,
            ));
        }
        let application = request.application;
        let history = application
            .installed_schema()
            .installed_history_query::<H>()
            .map_err(Denial::Installation)?;
        let truth = self
            .basis
            .select_on(phase, application)
            .map_err(product_selection)?;
        self.pages.read(
            &HistoryReader { request },
            phase,
            &history,
            &truth,
            read,
            metadata,
            limits,
            continuation,
        )
    }
}

impl<S: ApplicationSchema, H: ApplicationHistoryQueryBinding<S>> HistoryPages<S, H> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn read<RC, RO, RI, MC, MO, MI>(
        &mut self,
        reader: &HistoryReader<'_, '_, '_, S>,
        phase: &AdvancementPhase<'_>,
        history: &WorthQueryInstalledApplicationHistoryQuery<S, H>,
        truth: &WorthQuerySelectedProductOperation<'_, S>,
        read: &WorthQueryGovernedReadAccess<S, RC, RO, RI>,
        metadata: &WorthQueryGovernedReadAccess<S, MC, MO, MI>,
        limits: WorthQueryApplicationHistoryPageLimits,
        continuation: Option<HistoryRefValue>,
    ) -> Result<WorthQueryApplicationHistoryPage, Denial>
    where
        RO: ApplicationOperationMarkerIdentity<S> + 'static,
        RO::InputBinding: ApplicationStructuredValueBinding<Value = RI>,
        RI: ApplicationCapabilityRequest<S, RC, Scope = HistoryScope<S, H>> + Clone + 'static,
        MO: ApplicationOperationMarkerIdentity<S> + 'static,
        MO::InputBinding: ApplicationStructuredValueBinding<Value = MI>,
        MI: ApplicationCapabilityRequest<S, MC, Scope = HistoryScope<S, H>> + Clone + 'static,
    {
        reader
            .request
            .application
            .read_governed_application_history(
                phase,
                history,
                reader.request.principal,
                &self.subjects,
                &mut self.cursor,
                reader.security(phase)?,
                truth,
                reader.admit::<H::SubjectRead, _, _, _>(phase, read)?,
                reader.admit::<H::SubjectRead, _, _, _>(phase, metadata)?,
                reader.request.scope,
                limits,
                continuation,
            )
            .map_err(Denial::History)
    }
}

impl<'application, 'principal, 'scope, Schema, Intent>
    WorthQueryApplicationQueryRequest<'application, 'principal, 'scope, Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema>,
    <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
        ApplicationQueryScopeResolution<Schema, <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity>,
    <<Intent::Binding as ApplicationQueryBinding<Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value:
        WorthQueryApplicationProjection<Schema, <Intent::Binding as ApplicationQueryBinding<Schema>>::Query>,
{
    /// Open a cursor that retains the exact authorized source but must
    /// readmit a request and both grants for every page.
    pub fn retain_governed_history_in_advancement<H, RC, RO, RI, MC, MO, MI>(
        self,
        phase: &AdvancementPhase<'_>,
        read: &WorthQueryGovernedReadAccess<Schema, RC, RO, RI>,
        metadata: &WorthQueryGovernedReadAccess<Schema, MC, MO, MI>,
        limits: WorthQueryGovernedHistoryLimits,
    ) -> Result<WorthQueryRetainedGovernedHistory<Schema, H>, Denial>
    where
        H: ApplicationHistoryQueryBinding<Schema, SubjectRead = Intent::Binding>,
        RO: ApplicationOperationMarkerIdentity<Schema> + 'static,
        RO::InputBinding: ApplicationStructuredValueBinding<Value = RI>,
        RI: ApplicationCapabilityRequest<Schema, RC, Scope = ScopeEntity<Schema, Intent>> + Clone + 'static,
        MO: ApplicationOperationMarkerIdentity<Schema> + 'static,
        MO::InputBinding: ApplicationStructuredValueBinding<Value = MI>,
        MI: ApplicationCapabilityRequest<Schema, MC, Scope = ScopeEntity<Schema, Intent>> + Clone + 'static,
    {
        let opened = self.open_history(phase, read, metadata, limits)?;
        Ok(WorthQueryRetainedGovernedHistory {
            branch: opened.reader.request.branch,
            basis: WorthQueryApplicationReadObservation::new(opened.truth.retain_application_read()),
            pages: opened.pages,
        })
    }

    pub(super) fn open_history<H, RC, RO, RI, MC, MO, MI>(
        self,
        phase: &AdvancementPhase<'_>,
        read: &WorthQueryGovernedReadAccess<Schema, RC, RO, RI>,
        metadata: &WorthQueryGovernedReadAccess<Schema, MC, MO, MI>,
        limits: WorthQueryGovernedHistoryLimits,
    ) -> Result<OpenHistory<'application, 'principal, 'scope, Schema, H>, Denial>
    where
        H: ApplicationHistoryQueryBinding<Schema, SubjectRead = Intent::Binding>,
        RO: ApplicationOperationMarkerIdentity<Schema> + 'static,
        RO::InputBinding: ApplicationStructuredValueBinding<Value = RI>,
        RI: ApplicationCapabilityRequest<Schema, RC, Scope = ScopeEntity<Schema, Intent>> + Clone + 'static,
        MO: ApplicationOperationMarkerIdentity<Schema> + 'static,
        MO::InputBinding: ApplicationStructuredValueBinding<Value = MI>,
        MI: ApplicationCapabilityRequest<Schema, MC, Scope = ScopeEntity<Schema, Intent>> + Clone + 'static,
    {
        let reader = HistoryReader {
            request: WorthQueryApplicationRequest {
                application: self.application,
                principal: self.principal,
                scope: self.scope,
                branch: self.branch,
            },
        };
        let history = self.history_binding::<H>()?;
        let pinned = self.retained.clone();
        let subjects = self.with_admitted_history_capture(
            phase, &reader, &history, read, metadata, limits.capture,
            |application, capture| application.execute_application_history_capture(phase, capture)
                .map(|result| result.into_parts().1),
        )?;
        let application = reader.request.application;
        let truth = match pinned.as_deref() {
            Some(observation) => application.select_application_read_observation(phase, observation),
            None => application.on_branch(reader.request.branch).select(phase),
        }.map_err(product_selection)?;
        let cursor = application.open_governed_application_history(
            phase,
            &history,
            reader.request.principal,
            &subjects,
            reader.security(phase)?,
            &truth,
            reader.admit::<Intent::Binding, _, _, _>(phase, read)?,
            reader.admit::<Intent::Binding, _, _, _>(phase, metadata)?,
            reader.request.scope,
            limits.page,
        ).map_err(Denial::History)?;
        Ok(OpenHistory { reader, binding: history, truth, pages: HistoryPages { subjects, cursor } })
    }
}

fn product_selection(
    cause: worth_query_execution::facade::primary_graph::WorthQueryProductBranchAdmissionDenial,
) -> Denial {
    Denial::Request(WorthQueryApplicationRequestQueryDenial::ProductSelection(
        cause,
    ))
}
