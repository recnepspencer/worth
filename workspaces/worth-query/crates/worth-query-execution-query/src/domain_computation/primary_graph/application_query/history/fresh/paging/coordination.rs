use super::super::super::super::admission::prepare_governed_access;
use super::super::super::session;
use super::super::super::SubjectScope;
use super::super::super::WorthQueryApplicationHistoryCursor as Cursor;
use super::super::super::WorthQueryApplicationHistoryPage as Page;
use super::*;
use crate::domain_computation::authorization::WorthQueryAdmittedApplicationCapabilityAccess as CapabilityAccess;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityRequest;
use worth_query_declaration::facade::application_query::HistoryRefValue;
use worth_query_execution_contracts::facade::WorthQueryApplicationHistoryPageLimits as Limits;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Both authored disclosure contracts must admit Public decisions. The captured
    /// source grants provenance only; a fresh session grants this page's read authority.
    #[allow(clippy::too_many_arguments)]
    pub fn read_application_history<'a, History>(
        &'a self,
        phase: &WorthQueryAdvancementPhase<'_>,
        history: &'a WorthQueryInstalledApplicationHistoryQuery<Schema, History>,
        external: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        subjects: &Subjects<Schema, History>,
        cursor: &mut Cursor<Schema, History>,
        security: WorthQuerySelectedProductOperation<'a, Schema>,
        truth: &WorthQuerySelectedProductOperation<'a, Schema>,
        request: &'a WorthQueryRequestScope,
        limits: Limits,
    ) -> Result<Page, Denial>
    where
        History: ApplicationHistoryQueryBinding<Schema>,
    {
        self.read_history_with(
            phase,
            history,
            external,
            subjects,
            cursor,
            security,
            truth,
            request,
            limits,
            session::ExpectedHistoryPosition::Retained,
            |_| Ok((None, None)),
        )
    }

    /// Each actual typed capability is prepared for its own purpose on the same fresh session.
    #[allow(clippy::too_many_arguments)]
    pub fn read_governed_application_history<
        'a,
        History,
        ReadCapability,
        ReadOperation,
        ReadInput,
        MetadataCapability,
        MetadataOperation,
        MetadataInput,
    >(
        &'a self,
        phase: &WorthQueryAdvancementPhase<'_>,
        history: &'a WorthQueryInstalledApplicationHistoryQuery<Schema, History>,
        external: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        subjects: &Subjects<Schema, History>,
        cursor: &mut Cursor<Schema, History>,
        security: WorthQuerySelectedProductOperation<'a, Schema>,
        truth: &WorthQuerySelectedProductOperation<'a, Schema>,
        read: CapabilityAccess<Schema, ReadCapability, ReadOperation, ReadInput>,
        metadata: CapabilityAccess<Schema, MetadataCapability, MetadataOperation, MetadataInput>,
        request: &'a WorthQueryRequestScope,
        limits: Limits,
        reference: Option<HistoryRefValue>,
    ) -> Result<Page, Denial>
    where
        History: ApplicationHistoryQueryBinding<Schema>,
        ReadInput: ApplicationCapabilityRequest<
            Schema,
            ReadCapability,
            Scope = SubjectScope<Schema, History>,
        >,
        MetadataInput: ApplicationCapabilityRequest<
            Schema,
            MetadataCapability,
            Scope = SubjectScope<Schema, History>,
        >,
    {
        self.read_history_with(
            phase,
            history,
            external,
            subjects,
            cursor,
            security,
            truth,
            request,
            limits,
            session::ExpectedHistoryPosition::Reference(reference),
            |access| {
                Ok((
                    Some(
                        prepare_governed_access(
                            self,
                            history.subject_read().query(),
                            access,
                            read,
                            request,
                        )
                        .map_err(Denial::Query)?,
                    ),
                    Some(
                        prepare_governed_access(
                            self,
                            history.subject_read().query(),
                            access,
                            metadata,
                            request,
                        )
                        .map_err(Denial::Query)?,
                    ),
                ))
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn read_application_history_with_governed_subject<
        'a,
        History,
        Capability,
        Operation,
        Input,
    >(
        &'a self,
        phase: &WorthQueryAdvancementPhase<'_>,
        history: &'a WorthQueryInstalledApplicationHistoryQuery<Schema, History>,
        external: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        subjects: &Subjects<Schema, History>,
        cursor: &mut Cursor<Schema, History>,
        security: WorthQuerySelectedProductOperation<'a, Schema>,
        truth: &WorthQuerySelectedProductOperation<'a, Schema>,
        read: CapabilityAccess<Schema, Capability, Operation, Input>,
        request: &'a WorthQueryRequestScope,
        limits: Limits,
    ) -> Result<Page, Denial>
    where
        History: ApplicationHistoryQueryBinding<Schema>,
        Input:
            ApplicationCapabilityRequest<Schema, Capability, Scope = SubjectScope<Schema, History>>,
    {
        self.read_history_with(
            phase,
            history,
            external,
            subjects,
            cursor,
            security,
            truth,
            request,
            limits,
            session::ExpectedHistoryPosition::Retained,
            |access| {
                Ok((
                    Some(
                        prepare_governed_access(
                            self,
                            history.subject_read().query(),
                            access,
                            read,
                            request,
                        )
                        .map_err(Denial::Query)?,
                    ),
                    None,
                ))
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn read_application_history_with_governed_metadata<
        'a,
        History,
        Capability,
        Operation,
        Input,
    >(
        &'a self,
        phase: &WorthQueryAdvancementPhase<'_>,
        history: &'a WorthQueryInstalledApplicationHistoryQuery<Schema, History>,
        external: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        subjects: &Subjects<Schema, History>,
        cursor: &mut Cursor<Schema, History>,
        security: WorthQuerySelectedProductOperation<'a, Schema>,
        truth: &WorthQuerySelectedProductOperation<'a, Schema>,
        metadata: CapabilityAccess<Schema, Capability, Operation, Input>,
        request: &'a WorthQueryRequestScope,
        limits: Limits,
    ) -> Result<Page, Denial>
    where
        History: ApplicationHistoryQueryBinding<Schema>,
        Input:
            ApplicationCapabilityRequest<Schema, Capability, Scope = SubjectScope<Schema, History>>,
    {
        self.read_history_with(
            phase,
            history,
            external,
            subjects,
            cursor,
            security,
            truth,
            request,
            limits,
            session::ExpectedHistoryPosition::Retained,
            |access| {
                Ok((
                    None,
                    Some(
                        prepare_governed_access(
                            self,
                            history.subject_read().query(),
                            access,
                            metadata,
                            request,
                        )
                        .map_err(Denial::Query)?,
                    ),
                ))
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn read_history_with<'a, History>(
        &'a self,
        phase: &WorthQueryAdvancementPhase<'_>,
        history: &'a WorthQueryInstalledApplicationHistoryQuery<Schema, History>,
        external: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        subjects: &Subjects<Schema, History>,
        cursor: &mut Cursor<Schema, History>,
        security: WorthQuerySelectedProductOperation<'a, Schema>,
        truth: &WorthQuerySelectedProductOperation<'a, Schema>,
        request: &'a WorthQueryRequestScope,
        limits: Limits,
        expected: session::ExpectedHistoryPosition,
        authorize: impl for<'fresh> FnOnce(
            &SubjectAccess<'fresh, Schema, History>,
        ) -> Result<PendingDecisions, Denial>,
    ) -> Result<Page, Denial>
    where
        History: ApplicationHistoryQueryBinding<Schema>,
    {
        let execution = request_for(self, phase)?;
        let (page, successor) = with_session(
            self,
            execution,
            history,
            external,
            subjects,
            security,
            truth,
            request,
            authorize,
            |plan, metadata| {
                session::page(
                    execution, self, plan, metadata, subjects, cursor, limits, expected,
                )
            },
        )?;
        // The immutable staged position becomes current only after the actual session
        // and originating request have accepted the entire page.
        *cursor = successor;
        Ok(page)
    }
}
