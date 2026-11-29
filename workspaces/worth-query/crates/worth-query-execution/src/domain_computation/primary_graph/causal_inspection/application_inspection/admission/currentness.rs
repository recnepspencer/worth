//! Current original-branch authority is checked before lookup and before release.
use super::*;
use crate::domain_computation::primary_graph::{
    admitted_capture::{checkpoint, run_retained_stage, RetainedStorageDenial},
    WorthQueryPrincipalResolutionMode,
};
use worth_execution::MapKernelFailure;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;

impl<Schema: ApplicationSchema, Scope> InspectionRead<'_, '_, Schema, Scope> {
    /// Returns this session's exact proof after current authority and request checks.
    /// Intermediate reads discard it; the terminal obtains its own fresh proof.
    pub(super) fn check(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<WorthQuerySessionInspectionReadProof, InspectionAdmissionDenial> {
        require_request(execution, self.request)?;
        for (target, governance, subject) in
            std::iter::once((&self.target, &mut self.governance, self.scope.entity_id()))
                .chain(
                    self.diagnostic
                        .iter_mut()
                        .map(|v| (&self.target, v, self.scope.entity_id())),
                )
                .chain(self.source.iter_mut().flat_map(|source| {
                    [
                        (
                            &source.policy.target,
                            &mut source.policy.governance,
                            source.scope.entity_id(),
                        ),
                        (
                            &source.policy.target,
                            &mut source.policy.diagnostic,
                            source.scope.entity_id(),
                        ),
                    ]
                }))
        {
            if let Some(authorization) = governance.authorization_mut() {
                self.runtime
                    .inner
                    .refresh_capability_authorization_for_graph_work(
                        execution,
                        authorization,
                        &self.session,
                    )
                    .map_err(InspectionAdmissionDenial::Capability)?;
            }
            if !governance.authorization_belongs_to_session(self.session.identity())
                || !governance.inspection_matches(
                    &self.session,
                    target,
                    &target.parameters(),
                    self.principal,
                    subject,
                )
            {
                return Err(InspectionAdmissionDenial::ForeignIssuedAccess);
            }
        }
        if !self
            .authorization
            .belongs_to_session(self.session.identity())
            || self.target.needs_diagnostic() != self.diagnostic.is_some()
            || self.target.connection_source().is_some() != self.source.is_some()
            || self.source.as_ref().is_some_and(|source| {
                !source
                    .policy
                    .authorization
                    .belongs_to_session(self.session.identity())
            })
        {
            return Err(InspectionAdmissionDenial::ForeignIssuedAccess);
        }
        let product = self
            .session
            .authorization_product()
            .ok_or(InspectionAdmissionDenial::ForeignIssuedAccess)?;
        let security = self
            .runtime
            .inner
            .admit_product_security_basis(execution, product)
            .map_err(InspectionAdmissionDenial::Security)?;
        let graph = self
            .runtime
            .inner
            .runtime
            .primary_graph()
            .ok_or(InspectionAdmissionDenial::MissingGraph)?;
        let resolution = graph.retain_entity_resolution_context();
        let read = run_retained_stage(execution, self.memory, |context, memory| {
            checkpoint(context, 1).map_err(MapKernelFailure::Stop)?;
            let bytes = self
                .basis
                .retained_clone_heap_bytes()
                .ok_or(MapKernelFailure::Domain(RetainedStorageDenial::Overflow))?;
            checkpoint(context, bytes).map_err(MapKernelFailure::Stop)?;
            if let Some(memory) = memory {
                memory.resize(bytes).map_err(MapKernelFailure::Domain)?;
            }
            let target_port: Arc<
                dyn worth_query_execution_runtime::facade::ports::InspectionTargetPort,
            > = Arc::clone(&self.target)
                as Arc<dyn worth_query_execution_runtime::facade::ports::InspectionTargetPort>;
            Ok(self.session.execute_inspection_read(
                execution,
                &target_port,
                &self.basis,
                |relational, _| {
                    let snapshot = security.snapshot_handle();
                    self.authorization
                        .validate_currentness_in(
                            execution,
                            relational,
                            snapshot,
                            self.runtime.inner.runtime.authorization_ref().bridge(),
                        )
                        .map_err(InspectionAdmissionDenial::CurrentAuthorization)?;
                    if let Some(source) = &self.source {
                        source
                            .policy
                            .authorization
                            .validate_currentness_in(
                                execution,
                                relational,
                                snapshot,
                                self.runtime.inner.runtime.authorization_ref().bridge(),
                            )
                            .map_err(InspectionAdmissionDenial::CurrentAuthorization)?;
                    }
                    for governance in std::iter::once(&self.governance)
                        .chain(self.diagnostic.iter())
                        .chain(self.source.iter().flat_map(|source| {
                            [&source.policy.governance, &source.policy.diagnostic]
                        }))
                    {
                        if let Some(authorization) = governance.authorization() {
                            authorization
                                .validate_currentness_in(
                                    execution,
                                    relational,
                                    snapshot,
                                    self.runtime.inner.runtime.authorization_ref().bridge(),
                                )
                                .map_err(InspectionAdmissionDenial::CurrentAuthorization)?;
                        }
                    }
                    resolution
                        .at_snapshot(
                            relational,
                            snapshot,
                            WorthQueryPrincipalResolutionMode::Ordinary,
                        )
                        .and_then(|truth| {
                            truth.validate_entity_freshness(execution, self.scope)?;
                            if let Some(source) = &self.source {
                                source.scope.validate_currentness(&truth, execution)?;
                            }
                            Ok(())
                        })
                        .map_err(InspectionAdmissionDenial::Scope)
                },
            ))
        })
        .map_err(InspectionAdmissionDenial::Storage)?;
        let (checked, proof) = read.map_err(InspectionAdmissionDenial::Read)?;
        checked?;
        require_request(execution, self.request)?;
        Ok(proof)
    }
}

mod court_doors_for_test;
