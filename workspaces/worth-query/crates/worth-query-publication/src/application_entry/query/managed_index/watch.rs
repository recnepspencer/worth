//! Bound requests authorize every whole-Parent opening and refresh independently.
use super::governed::Scope;
use super::*;
use crate::application_entry::query::governance::QueryGovernance;
use worth_query_declaration::facade::{
    application_capability::{ApplicationCapabilityRef, ApplicationCapabilityRequest},
    application_schema::{ApplicationOperationMarkerIdentity, ApplicationOperationRef},
};
mod revocation;
use std::sync::Arc;
use worth_query_execution::facade::primary_graph::{
    BridgeLiveSubscriptionOptions, BridgeLiveSubscriptionWake, WorthQueryManagedIndexWatch,
    WorthQueryManagedIndexWatchOutcome,
};

type Row<S, B> =
    <<B as ApplicationQueryBinding<S>>::ResultBinding as ApplicationStructuredValueBinding>::Value;
type Query<S, B> = <B as ApplicationQueryBinding<S>>::Query;
type OpenedWatch<S, B, I> = (
    WorthQueryPublishedApplicationResult<Query<S, B>, Row<S, B>>,
    WorthQueryManagedIndexWatch<S, I>,
);

impl<'application, 'principal, 'scope, Schema, Intent>
    WorthQueryApplicationQueryRequest<'application, 'principal, 'scope, Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema>,
{
    /// Select the Bridge delivery window and wake for this managed-index watch.
    pub fn with_watch_delivery(
        mut self,
        options: BridgeLiveSubscriptionOptions,
        wake: Option<Arc<BridgeLiveSubscriptionWake>>,
    ) -> Self {
        self.watch_options = Some(options);
        self.watch_wake = wake;
        self
    }

    /// Reads the full Parent and opens an inverse-routed current-refresh watch.
    /// The Parent declares Live eligibility and uses the configured maintained
    /// predicate provider. Each subsequent call supplies a fresh bound request.
    pub fn watch_index<I: ApplicationManagedIndexBinding<Schema>>(
        self,
    ) -> Result<OpenedWatch<Schema, Intent::Binding, I>, WorthQueryApplicationRequestQueryDenial>
    where
        <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        Row<Schema, Intent::Binding>:
            WorthQueryApplicationProjection<Schema, Query<Schema, Intent::Binding>>,
    {
        let application = self.application;
        let request = self.scope;
        let mut completed = None;
        let advancement = application
            .with_application_advancement(request, |phase| {
                completed = Some(self.watch_index_in_advancement::<I>(&phase));
            })
            .map_err(WorthQueryApplicationRequestQueryDenial::ExecutionRequest);
        completion::completed_effect(advancement, completed)
    }

    /// Borrowed-phase counterpart to [`Self::watch_index`].
    pub(crate) fn watch_index_in_advancement<I: ApplicationManagedIndexBinding<Schema>>(
        self,
        phase: &AdvancementPhase<'_>,
    ) -> Result<OpenedWatch<Schema, Intent::Binding, I>, WorthQueryApplicationRequestQueryDenial>
    where
        <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        Row<Schema, Intent::Binding>:
            WorthQueryApplicationProjection<Schema, Query<Schema, Intent::Binding>>,
    {
        self.watch_index_with_delivery_in_advancement::<I>(phase, None, None)
    }

    /// Opens a managed watch with the selected Bridge delivery policy and wake.
    pub fn watch_index_with_delivery_in_advancement<I: ApplicationManagedIndexBinding<Schema>>(
        self,
        phase: &AdvancementPhase<'_>,
        options: Option<BridgeLiveSubscriptionOptions>,
        wake: Option<Arc<BridgeLiveSubscriptionWake>>,
    ) -> Result<OpenedWatch<Schema, Intent::Binding, I>, WorthQueryApplicationRequestQueryDenial>
    where
        <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        Row<Schema, Intent::Binding>:
            WorthQueryApplicationProjection<Schema, Query<Schema, Intent::Binding>>,
    {
        let options = options.or(self.watch_options);
        let wake = wake.or_else(|| self.watch_wake.clone());
        self.with_admitted_query(phase, |application, binding, external, plan| {
            open_admitted_watch::<Schema, Intent::Binding, I>(
                phase,
                application,
                binding,
                external,
                plan,
                options,
                wake,
            )
        })
    }

    /// Refreshes the whole Parent for the next notification. Notification B and
    /// the independently completed current read C are identified separately.
    pub fn next_watch<I: ApplicationManagedIndexBinding<Schema>>(
        self,
        watch: &mut WorthQueryManagedIndexWatch<Schema, I>,
    ) -> Result<
        WorthQueryManagedIndexWatchOutcome<
            Query<Schema, Intent::Binding>,
            Row<Schema, Intent::Binding>,
        >,
        WorthQueryApplicationRequestQueryDenial,
    >
    where
        <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        Row<Schema, Intent::Binding>:
            WorthQueryApplicationProjection<Schema, Query<Schema, Intent::Binding>>,
    {
        let application = self.application;
        let request = self.scope;
        let mut completed = None;
        let advancement = application
            .with_application_advancement(request, |phase| {
                completed = Some(self.next_watch_in_advancement::<I>(&phase, watch));
            })
            .map_err(WorthQueryApplicationRequestQueryDenial::ExecutionRequest);
        finish_next(advancement, completed)
    }

    /// Refreshes the whole Parent for the next notification under an explicit
    /// allocation policy while preserving any `Delivered` update after ACK.
    pub fn next_watch_with_allocation<I: ApplicationManagedIndexBinding<Schema>>(
        self,
        watch: &mut WorthQueryManagedIndexWatch<Schema, I>,
        allocation_policy: worth_query_execution::facade::runtime::ExecutionAllocationPolicy<
            '_,
            '_,
        >,
    ) -> Result<
        WorthQueryManagedIndexWatchOutcome<
            Query<Schema, Intent::Binding>,
            Row<Schema, Intent::Binding>,
        >,
        WorthQueryApplicationRequestQueryDenial,
    >
    where
        <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        Row<Schema, Intent::Binding>:
            WorthQueryApplicationProjection<Schema, Query<Schema, Intent::Binding>>,
    {
        let application = self.application;
        let request = self.scope;
        let mut completed = None;
        let advancement = application
            .with_funded_application_advancement(request, allocation_policy, |phase| {
                completed = Some(self.next_watch_in_advancement::<I>(&phase, watch));
            })
            .map_err(WorthQueryApplicationRequestQueryDenial::ExecutionRequest);
        finish_next(advancement, completed)
    }

    /// Borrowed-phase counterpart to [`Self::next_watch`].
    pub(crate) fn next_watch_in_advancement<I: ApplicationManagedIndexBinding<Schema>>(
        self,
        phase: &AdvancementPhase<'_>,
        watch: &mut WorthQueryManagedIndexWatch<Schema, I>,
    ) -> Result<
        WorthQueryManagedIndexWatchOutcome<
            Query<Schema, Intent::Binding>,
            Row<Schema, Intent::Binding>,
        >,
        WorthQueryApplicationRequestQueryDenial,
    >
    where
        <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        Row<Schema, Intent::Binding>:
            WorthQueryApplicationProjection<Schema, Query<Schema, Intent::Binding>>,
    {
        let outcome = self.with_admitted_query(phase, |application, binding, external, plan| {
            application
                .next_application_managed_index_watch::<Intent::Binding, I>(
                    phase, binding, external, plan, watch,
                )
                .map_err(WorthQueryApplicationRequestQueryDenial::ManagedIndex)
        });
        revocation::cancel_if_revoked(watch, outcome)
    }

    /// Opens a complete maintained Parent watch after fresh current capability admission.
    pub fn watch_index_governed<I, Capability, Operation, Input>(
        self,
        capability: ApplicationCapabilityRef<Schema, Capability>,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        input: Input,
    ) -> Result<OpenedWatch<Schema, Intent::Binding, I>, WorthQueryApplicationRequestQueryDenial>
    where
        <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        Row<Schema, Intent::Binding>:
            WorthQueryApplicationProjection<Schema, Query<Schema, Intent::Binding>>,
        I: ApplicationManagedIndexBinding<Schema>,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + 'static,
    {
        let options = self.watch_options;
        let wake = self.watch_wake.clone();
        let governance = QueryGovernance::Capability {
            capability,
            operation,
            input,
        };
        let application = self.application;
        let request = self.scope;
        let mut completed = None;
        let advancement = application
            .with_application_advancement(request, |phase| {
                if self.retained.is_some() {
                    completed = Some(Err(WorthQueryApplicationRequestQueryDenial::RequestMode));
                    return;
                }
                completed = Some(self.with_admitted_governed_query(
                    &phase,
                    governance,
                    |application, binding, external, plan| {
                        open_admitted_watch::<Schema, Intent::Binding, I>(
                            &phase,
                            application,
                            binding,
                            external,
                            plan,
                            options,
                            wake,
                        )
                    },
                ));
            })
            .map_err(WorthQueryApplicationRequestQueryDenial::ExecutionRequest);
        completion::completed_effect(advancement, completed)
    }

    /// Freshly admits capability and Parent READ before inspecting or acknowledging notifications.
    pub fn next_watch_governed<I, Capability, Operation, Input>(
        self,
        watch: &mut WorthQueryManagedIndexWatch<Schema, I>,
        capability: ApplicationCapabilityRef<Schema, Capability>,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        input: Input,
    ) -> Result<
        WorthQueryManagedIndexWatchOutcome<
            Query<Schema, Intent::Binding>,
            Row<Schema, Intent::Binding>,
        >,
        WorthQueryApplicationRequestQueryDenial,
    >
    where
        <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        Row<Schema, Intent::Binding>:
            WorthQueryApplicationProjection<Schema, Query<Schema, Intent::Binding>>,
        I: ApplicationManagedIndexBinding<Schema>,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + 'static,
    {
        let application = self.application;
        let request = self.scope;
        let mut completed = None;
        let advancement = application
            .with_application_advancement(request, |phase| {
                if self.retained.is_some() {
                    completed = Some(Err(WorthQueryApplicationRequestQueryDenial::RequestMode));
                    return;
                }
                completed = Some(self.with_admitted_governed_query(
                    &phase,
                    QueryGovernance::Capability {
                        capability,
                        operation,
                        input,
                    },
                    |application, binding, external, plan| {
                        application
                            .next_application_managed_index_watch::<Intent::Binding, I>(
                                &phase, binding, external, plan, watch,
                            )
                            .map_err(WorthQueryApplicationRequestQueryDenial::ManagedIndex)
                    },
                ));
            })
            .map_err(WorthQueryApplicationRequestQueryDenial::ExecutionRequest);
        revocation::cancel_if_revoked(watch, finish_next(advancement, completed))
    }
}

fn finish_next<Q, R>(
    advancement: Result<(), WorthQueryApplicationRequestQueryDenial>,
    completed: Option<
        Result<WorthQueryManagedIndexWatchOutcome<Q, R>, WorthQueryApplicationRequestQueryDenial>,
    >,
) -> Result<WorthQueryManagedIndexWatchOutcome<Q, R>, WorthQueryApplicationRequestQueryDenial> {
    match (advancement, completed) {
        (_, Some(Ok(outcome)))
            if matches!(&outcome, WorthQueryManagedIndexWatchOutcome::Delivered(_)) =>
        {
            Ok(outcome)
        }
        (Err(cause), _) => Err(cause),
        (Ok(()), Some(outcome)) => outcome,
        (Ok(()), None) => unreachable!("completed advancement ran the managed watch body"),
    }
}

fn open_admitted_watch<S, B, I>(
    phase: &AdvancementPhase<'_>,
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    binding: &worth_query_installation::facade::WorthQueryInstalledApplicationQueryBinding<S, B>,
    external: &WorthQueryAuthenticatedExternalPrincipal<S>,
    plan: crate::application_entry::query::admitted::RequestPlan<'_, S, B>,
    options: Option<BridgeLiveSubscriptionOptions>,
    wake: Option<Arc<BridgeLiveSubscriptionWake>>,
) -> Result<OpenedWatch<S, B, I>, WorthQueryApplicationRequestQueryDenial>
where
    S: ApplicationSchema,
    B: ApplicationQueryBinding<S>,
    I: ApplicationManagedIndexBinding<S>,
    Row<S, B>: WorthQueryApplicationProjection<S, Query<S, B>>,
{
    application
        .open_application_managed_index_watch::<B, I>(phase, binding, external, plan, options, wake)
        .map(|(read, watch)| {
            (
                publish_application_result(read.into_admitted_disclosed()),
                watch,
            )
        })
        .map_err(WorthQueryApplicationRequestQueryDenial::ManagedIndex)
}
