//! Managed watches carry their governance through every delivery.

use super::*;
use crate::session::SessionLive;
use std::sync::Arc;
use worth_query_execution::facade::primary_graph::{
    BridgeLiveSubscriptionOptions, BridgeLiveSubscriptionWake,
};
use worth_query_publication::facade::application_entry::WorthQueryGovernedReadAccess;

type Denial = WorthQueryApplicationRequestQueryDenial;
type RefreshDenial = WorthQueryTypedManagedIndexRefreshDenial;

/// A managed watch whose snapshots are refreshed under the same governed request.
#[must_use = "close the managed-index watch when finished"]
pub struct GovernedManagedWatch<'approval, S, I, C, O, Input>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexQueryIntent<S>,
    QueryRow<S, I>: WorthQueryApplicationProjection<S, QueryMarker<S, I>>,
{
    inner: WorthQueryTypedManagedIndexWatch<S, I>,
    access: WorthQueryGovernedReadAccess<S, C, O, Input>,
    approval: Option<&'approval WorthQueryApprovedElevation>,
}

impl<S, I, C, O, Input> GovernedManagedWatch<'_, S, I, C, O, Input>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexQueryIntent<S> + Clone,
    <QueryBinding<S, I> as ApplicationQueryBinding<S>>::ScopeBinding:
        ApplicationQueryScopeResolution<
            S,
            <QueryBinding<S, I> as ApplicationQueryBinding<S>>::PrincipalIdentity,
        >,
    QueryRow<S, I>: WorthQueryApplicationProjection<S, QueryMarker<S, I>>,
    O: ApplicationOperationMarkerIdentity<S> + 'static,
    O::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
    Input: ApplicationCapabilityRequest<S, C, Scope = QueryScope<S, I>> + Clone + 'static,
{
    pub fn current(&self) -> Option<&[QueryRow<S, I>]> {
        self.inner.current()
    }

    pub const fn last_notification(&self) -> Option<&WorthQueryCommittedProductPublication> {
        self.inner.last_notification()
    }

    pub fn refresh<P>(
        &mut self,
        session: &WorthQueryHostSession<'_, S, P>,
    ) -> Result<Option<&[QueryRow<S, I>]>, RefreshDenial> {
        let scope = session.fresh_scope();
        let principal = session.call_principal();
        let query = session
            .request_as(&principal, &scope)
            .query(self.inner.intent.clone());
        let query = match self.inner.result_limit {
            Some(limit) => query.limit_results(limit),
            None => query,
        };
        let outcome = session
            .with_funded_advancement(&scope, |phase| {
                query.next_watch_governed_in_advancement(
                    &phase,
                    &mut self.inner.watch,
                    &self.access,
                    self.approval,
                )
            })
            .map_err(Denial::ExecutionRequest)
            .and_then(|outcome| outcome);
        match outcome {
            Ok(outcome) => self.inner.apply_outcome(outcome),
            Err(denial) => self.inner.refuse_query(denial),
        }
    }

    pub fn close(self) -> Result<(), WorthQueryManagedIndexDenial> {
        self.inner.close()
    }
}

impl<S: ApplicationSchema, P> SessionLive<'_, '_, S, P> {
    /// Open a managed-index watch with freshly admitted declared capability.
    pub fn watch_governed<I, C, O, Input>(
        &self,
        intent: I,
        access: WorthQueryGovernedReadAccess<S, C, O, Input>,
        options: Option<BridgeLiveSubscriptionOptions>,
        wake: Option<Arc<BridgeLiveSubscriptionWake>>,
    ) -> Result<GovernedManagedWatch<'static, S, I, C, O, Input>, Denial>
    where
        I: ApplicationManagedIndexQueryIntent<S> + Clone,
        <QueryBinding<S, I> as ApplicationQueryBinding<S>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                S,
                <QueryBinding<S, I> as ApplicationQueryBinding<S>>::PrincipalIdentity,
            >,
        QueryRow<S, I>: WorthQueryApplicationProjection<S, QueryMarker<S, I>>,
        O: ApplicationOperationMarkerIdentity<S> + 'static,
        O::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<S, C, Scope = QueryScope<S, I>> + Clone + 'static,
    {
        self.open_governed_watch(intent, access, None, options, wake)
    }

    /// Open a managed-index watch whose refreshes recheck the approved elevation.
    pub fn watch_approved<'approval, I, C, O, Input>(
        &self,
        intent: I,
        access: WorthQueryGovernedReadAccess<S, C, O, Input>,
        approval: &'approval WorthQueryApprovedElevation,
        options: Option<BridgeLiveSubscriptionOptions>,
        wake: Option<Arc<BridgeLiveSubscriptionWake>>,
    ) -> Result<GovernedManagedWatch<'approval, S, I, C, O, Input>, Denial>
    where
        I: ApplicationManagedIndexQueryIntent<S> + Clone,
        <QueryBinding<S, I> as ApplicationQueryBinding<S>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                S,
                <QueryBinding<S, I> as ApplicationQueryBinding<S>>::PrincipalIdentity,
            >,
        QueryRow<S, I>: WorthQueryApplicationProjection<S, QueryMarker<S, I>>,
        O: ApplicationOperationMarkerIdentity<S> + 'static,
        O::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<S, C, Scope = QueryScope<S, I>> + Clone + 'static,
    {
        self.open_governed_watch(intent, access, Some(approval), options, wake)
    }

    fn open_governed_watch<'approval, I, C, O, Input>(
        &self,
        intent: I,
        access: WorthQueryGovernedReadAccess<S, C, O, Input>,
        approval: Option<&'approval WorthQueryApprovedElevation>,
        options: Option<BridgeLiveSubscriptionOptions>,
        wake: Option<Arc<BridgeLiveSubscriptionWake>>,
    ) -> Result<GovernedManagedWatch<'approval, S, I, C, O, Input>, Denial>
    where
        I: ApplicationManagedIndexQueryIntent<S> + Clone,
        <QueryBinding<S, I> as ApplicationQueryBinding<S>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                S,
                <QueryBinding<S, I> as ApplicationQueryBinding<S>>::PrincipalIdentity,
            >,
        QueryRow<S, I>: WorthQueryApplicationProjection<S, QueryMarker<S, I>>,
        O: ApplicationOperationMarkerIdentity<S> + 'static,
        O::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<S, C, Scope = QueryScope<S, I>> + Clone + 'static,
    {
        let session = self.session;
        let scope = session.fresh_scope();
        let principal = session.call_principal();
        let result_limit = session.settings.query_result_limit;
        let request = session.request_as(&principal, &scope);
        let query = session
            .limit_query(request.query(intent.clone()))
            .with_watch_options(
                options.or(session.settings.live_delivery),
                wake.or_else(|| session.settings.live_wake.clone()),
            );
        let (result, watch) = session
            .with_funded_advancement(&scope, |phase| {
                query.watch_index_governed_in_advancement::<I::Index, _, _, _>(
                    &phase, &access, approval,
                )
            })
            .map_err(Denial::ExecutionRequest)??;
        Ok(GovernedManagedWatch {
            inner: WorthQueryTypedManagedIndexWatch {
                intent,
                watch,
                result_limit,
                current: Some(result.into_rows()),
                withheld: None,
                last_notification: None,
            },
            access,
            approval,
        })
    }
}
