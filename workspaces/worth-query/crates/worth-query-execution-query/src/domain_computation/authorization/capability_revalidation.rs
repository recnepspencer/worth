//! Current capability re-admission at privileged transitions.
use crate::domain_computation::authorization::fork_ceiling::CapabilityCeilingQuestion;
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
mod active_currentness;
use worth_query_execution_attempt::facade::domain_computation::authorization::capability_revalidation::denial as denial_mod;
use crate::domain_computation::authorization::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use denial_mod::{denial, inconsistent_refresh};
use worth_query_execution_attempt::facade::domain_computation::authorization::capability_revalidation::WorthQueryCapabilityRefresh;
mod installed_basis;
mod prepared_read;

use super::capability_decision_fact::CapabilityAuthorizationRefresh;
use worth_query_installation::facade::ApplicationSchema;

use super::delegation_admission::WorthQueryCapabilityObservationSource;
use super::retained_capability_request::WorthQueryRetainedCapabilityRequest;
use super::{
    WorthQueryOperationAuthorizationDenial, WorthQueryOperationAuthorizationDenialKind,
    WorthQueryRetainedCapabilityAuthorization,
};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;

pub use worth_query_execution_attempt::facade::domain_computation::authorization::capability_revalidation::observation;
pub use observation::WorthQueryCapabilityRevalidationObservation;

enum WorthQueryCapabilityRefreshTime<'sample> {
    Fresh,
    ReuseWhenTimelineMatches(&'sample super::WorthQueryRuntimeTimeSample),
}

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    pub fn refresh_capability_authorization_for_graph_work(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        authorization: &mut WorthQueryRetainedCapabilityAuthorization,
        graph_work: &crate::domain_computation::provider_session::WorthQueryManagedGraphWorkSession,
    ) -> Result<(), WorthQueryOperationAuthorizationDenial> {
        let product = graph_work.authorization_product().ok_or_else(|| {
            denial(
                WorthQueryOperationAuthorizationDenialKind::Refused(
                    AuthorizationRefusal::InconsistentDecision,
                ),
                "retained capability authorization",
            )
        })?;
        self.refresh_capability_authorization(
            execution,
            &mut authorization.refresh(),
            graph_work.identity(),
            product,
        )
    }

    pub fn refresh_admitted_capability_authorization<Operation, Input, Scope>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        admission: &mut super::WorthQueryAdmittedApplicationOperation<
            Schema,
            Operation,
            Input,
            Scope,
        >,
    ) -> Result<bool, WorthQueryOperationAuthorizationDenial> {
        let has_capability = admission
            .authorization()
            .ok_or_else(|| {
                denial(
                    WorthQueryOperationAuthorizationDenialKind::Refused(
                        AuthorizationRefusal::InconsistentDecision,
                    ),
                    admission.operation(),
                )
            })?
            .capability_authorization()
            .is_some();
        if !has_capability {
            return Ok(false);
        }
        let session_identity = admission.graph_work_session_identity();
        let operation = admission.operation().to_owned();
        let product = admission
            .graph_work()
            .mutation_product()
            .map(crate::basis::WorthQueryProductBranchLease::retained_clone)
            .ok_or_else(|| {
                denial(
                    WorthQueryOperationAuthorizationDenialKind::Refused(
                        AuthorizationRefusal::InconsistentDecision,
                    ),
                    &operation,
                )
            })?;
        let mut capability = admission
            .capability_authorization_refresh()
            .ok_or_else(|| {
                denial(
                    WorthQueryOperationAuthorizationDenialKind::Refused(
                        AuthorizationRefusal::InconsistentDecision,
                    ),
                    &operation,
                )
            })?;
        if !capability
            .authorization()
            .belongs_to_session(session_identity)
        {
            return Err(denial(
                WorthQueryOperationAuthorizationDenialKind::Refused(
                    AuthorizationRefusal::InconsistentDecision,
                ),
                &operation,
            ));
        }
        self.refresh_capability_authorization(
            execution,
            &mut capability,
            session_identity,
            product.read_lease_ref(),
        )?;
        Ok(true)
    }

    fn refresh_capability_authorization(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        authorization: &mut CapabilityAuthorizationRefresh<'_>,
        session_identity: crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
        product: &crate::basis::WorthQueryProductObservationLease,
    ) -> Result<(), WorthQueryOperationAuthorizationDenial> {
        let refresh = self.prepare_capability_refresh(
            authorization.authorization().request(),
            authorization
                .authorization()
                .capability_authority_identity(),
            session_identity,
            product,
            WorthQueryCapabilityRefreshTime::Fresh,
        )?;
        let observed = self.observe_active_capability_refresh(
            execution,
            authorization.authorization(),
            &refresh,
        )?;
        self.replace_active_capability_decision(authorization, &refresh, observed)?;
        self.refresh_supporting_authorization(execution, authorization, &refresh)
    }

    fn prepare_capability_refresh<'refresh>(
        &'refresh self,
        request: &WorthQueryRetainedCapabilityRequest,
        authority_identity: &str,
        session: crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity,
        product: &'refresh crate::basis::WorthQueryProductObservationLease,
        time: WorthQueryCapabilityRefreshTime<'_>,
    ) -> Result<WorthQueryCapabilityRefresh<'refresh>, WorthQueryOperationAuthorizationDenial> {
        let installed = self.installed_capability_plan(request)?;
        if authority_identity != installed.capability_authority_identity().as_ref() {
            return Err(denial(
                WorthQueryOperationAuthorizationDenialKind::Refused(
                    AuthorizationRefusal::PolicyNotInstalled,
                ),
                installed.contract().name(),
            ));
        }
        let sample = match time {
            WorthQueryCapabilityRefreshTime::ReuseWhenTimelineMatches(sample)
                if installed.request().timeline == sample.timeline() =>
            {
                sample.clone()
            }
            WorthQueryCapabilityRefreshTime::Fresh
            | WorthQueryCapabilityRefreshTime::ReuseWhenTimelineMatches(_) => {
                self.sample_capability_time(installed)?
            }
        };
        Ok(WorthQueryCapabilityRefresh {
            session,
            product,
            installed,
            sample,
        })
    }

    fn observe_active_capability_refresh(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        authorization: &WorthQueryRetainedCapabilityAuthorization,
        refresh: &WorthQueryCapabilityRefresh<'_>,
    ) -> Result<
        super::capability_observation::WorthQueryObservedCapabilityDecision,
        WorthQueryOperationAuthorizationDenial,
    > {
        let graph = self.runtime.primary_graph().ok_or_else(|| {
            denial(
                WorthQueryOperationAuthorizationDenialKind::Refused(
                    AuthorizationRefusal::ForeignRuntime,
                ),
                refresh.installed.contract().name(),
            )
        })?;
        let security = self
            .admit_product_security_basis(execution, refresh.product)
            .map_err(|denial| {
                super::denial::product_security_basis_denial(
                    denial,
                    refresh.installed.contract().name(),
                )
            })?;
        let observed = graph
            .integration_handle()
            .with_runtime(execution, |runtime| {
                let snapshot = security.snapshot_handle();

                self.runtime
                    .validate_active_capability_currentness(
                        execution,
                        runtime,
                        snapshot,
                        authorization,
                        refresh,
                    )
                    .and_then(|()| {
                        WorthQueryCapabilityRevalidationObservation::new(
                            refresh.session,
                            runtime,
                            snapshot,
                            self.runtime.authorization.bridge(),
                            refresh.installed,
                            authorization.request(),
                            &refresh.sample,
                        )
                        .observe_active_capability(
                            execution,
                            Some(authorization.grant()),
                            Some(authorization.decision()),
                        )
                    })
                    .and_then(|observed| {
                        self.require_capability_ceiling(
                            execution,
                            &CapabilityCeilingQuestion {
                                session: refresh.session,
                                relational: runtime,
                                snapshot,
                                installed: refresh.installed,
                                request: authorization.request(),
                                sample: &refresh.sample,
                            },
                        )
                        .map(|()| observed)
                    })
            })?;
        Ok(observed)
    }

    fn replace_active_capability_decision(
        &self,
        authorization: &mut CapabilityAuthorizationRefresh<'_>,
        refresh: &WorthQueryCapabilityRefresh<'_>,
        observed: super::capability_observation::WorthQueryObservedCapabilityDecision,
    ) -> Result<(), WorthQueryOperationAuthorizationDenial> {
        let grant = authorization.authorization().grant();
        let (fact, expiry) = observed.into_refresh_for_grant(grant).map_err(|()| {
            denial(
                WorthQueryOperationAuthorizationDenialKind::Refused(
                    AuthorizationRefusal::InconsistentDecision,
                ),
                refresh.installed.contract().name(),
            )
        })?;
        authorization
            .replace_current_session_decision(
                refresh.session,
                refresh.installed.capability_authority_identity().as_ref(),
                grant,
                refresh.sample.clone(),
                expiry,
                fact,
            )
            .map_err(|()| {
                denial(
                    WorthQueryOperationAuthorizationDenialKind::Refused(
                        AuthorizationRefusal::InconsistentDecision,
                    ),
                    refresh.installed.contract().name(),
                )
            })
    }

    fn refresh_supporting_authorization(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        authorization: &mut CapabilityAuthorizationRefresh<'_>,
        primary: &WorthQueryCapabilityRefresh<'_>,
    ) -> Result<(), WorthQueryOperationAuthorizationDenial> {
        let Some(supporting) = authorization.supporting() else {
            return Ok(());
        };
        let refresh = self.prepare_capability_refresh(
            supporting.request(),
            supporting.capability_authority_identity(),
            primary.session,
            primary.product,
            WorthQueryCapabilityRefreshTime::ReuseWhenTimelineMatches(&primary.sample),
        )?;
        let observed =
            self.observe_supporting_capability_refresh(execution, supporting, &refresh)?;
        let decision = observed
            .into_decision_for_grant(supporting.grant())
            .map_err(|()| inconsistent_refresh(&refresh))?;
        let replacement_denial = inconsistent_refresh(&refresh);
        authorization
            .replace_supporting_decision(refresh.session, refresh.sample, decision)
            .map_err(|()| replacement_denial)
    }

    fn observe_supporting_capability_refresh(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        supporting: &super::WorthQueryRetainedCapabilitySupport,
        refresh: &WorthQueryCapabilityRefresh<'_>,
    ) -> Result<
        super::capability_observation::WorthQueryObservedCapabilityDecision,
        WorthQueryOperationAuthorizationDenial,
    > {
        let graph = self.runtime.primary_graph().ok_or_else(|| {
            denial(
                WorthQueryOperationAuthorizationDenialKind::Refused(
                    AuthorizationRefusal::ForeignRuntime,
                ),
                refresh.installed.contract().name(),
            )
        })?;
        let security = self
            .admit_product_security_basis(execution, refresh.product)
            .map_err(|denial| {
                super::denial::product_security_basis_denial(
                    denial,
                    refresh.installed.contract().name(),
                )
            })?;
        graph
            .integration_handle()
            .with_runtime(execution, |runtime| {
                let snapshot = security.snapshot_handle();

                WorthQueryCapabilityRevalidationObservation::new(
                    refresh.session,
                    runtime,
                    snapshot,
                    self.runtime.authorization.bridge(),
                    refresh.installed,
                    supporting.request(),
                    &refresh.sample,
                )
                .observe_retained_capability(
                    execution,
                    supporting.posture(),
                    supporting.grant(),
                    Some(supporting.decision()),
                )
            })
    }
}
