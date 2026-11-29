//! Capability admission for both opening and polling a complete Parent watch.

use super::*;
use crate::application_entry::query::managed_index::governed::Scope;
use crate::application_entry::{query::governance::QueryGovernance, WorthQueryGovernedReadAccess};
use worth_query_declaration::facade::{
    application_capability::{ApplicationCapabilityRef, ApplicationCapabilityRequest},
    application_schema::{ApplicationOperationMarkerIdentity, ApplicationOperationRef},
};
use worth_query_execution::facade::primary_graph::WorthQueryApprovedElevation;

type WatchOutcome<S, I> = WorthQueryManagedIndexWatchOutcome<
    Query<S, <I as ApplicationQueryIntent<S>>::Binding>,
    Row<S, <I as ApplicationQueryIntent<S>>::Binding>,
>;
type Denial = WorthQueryApplicationRequestQueryDenial;

impl<Schema, Intent> WorthQueryApplicationQueryRequest<'_, '_, '_, Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema>,
    <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
        ApplicationQueryScopeResolution<
            Schema,
            <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
        >,
    Row<Schema, Intent::Binding>:
        WorthQueryApplicationProjection<Schema, Query<Schema, Intent::Binding>>,
{
    /// Opens a complete maintained Parent watch after fresh current capability admission.
    pub fn watch_index_governed<I, Capability, Operation, Input>(
        self,
        capability: ApplicationCapabilityRef<Schema, Capability>,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        input: Input,
    ) -> Result<OpenedWatch<Schema, Intent::Binding, I>, Denial>
    where
        I: ApplicationManagedIndexBinding<Schema>,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + 'static,
    {
        let governance = QueryGovernance::Capability {
            capability,
            operation,
            input,
        };
        let mut completed = None;
        let advancement = self
            .application
            .with_application_advancement(self.scope, |phase| {
                completed = Some(self.open_watch_governed::<I, _, _, _>(&phase, governance));
            })
            .map_err(Denial::ExecutionRequest);
        completion::completed_effect(advancement, completed)
    }

    /// Use the original caller-funded phase and this request's Bridge delivery settings.
    pub fn watch_index_governed_in_advancement<I, Capability, Operation, Input>(
        self,
        phase: &AdvancementPhase<'_>,
        access: &WorthQueryGovernedReadAccess<Schema, Capability, Operation, Input>,
        approved: Option<&WorthQueryApprovedElevation>,
    ) -> Result<OpenedWatch<Schema, Intent::Binding, I>, Denial>
    where
        I: ApplicationManagedIndexBinding<Schema>,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + Clone
            + 'static,
    {
        self.open_watch_governed::<I, _, _, _>(phase, governance(access, approved))
    }

    fn open_watch_governed<I, Capability, Operation, Input>(
        self,
        phase: &AdvancementPhase<'_>,
        governance: QueryGovernance<'_, Schema, Capability, Operation, Input>,
    ) -> Result<OpenedWatch<Schema, Intent::Binding, I>, Denial>
    where
        I: ApplicationManagedIndexBinding<Schema>,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + 'static,
    {
        if self.retained.is_some() {
            return Err(Denial::RequestMode);
        }
        let options = self.watch_options;
        let wake = self.watch_wake.clone();
        self.with_admitted_governed_query(
            phase,
            governance,
            |application, binding, external, plan| {
                open_admitted_watch::<Schema, Intent::Binding, I>(
                    phase,
                    application,
                    binding,
                    external,
                    plan,
                    options,
                    wake,
                )
            },
        )
    }

    /// Freshly admits capability and Parent READ before inspecting or acknowledging notifications.
    pub fn next_watch_governed<I, Capability, Operation, Input>(
        self,
        watch: &mut WorthQueryManagedIndexWatch<Schema, I>,
        capability: ApplicationCapabilityRef<Schema, Capability>,
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        input: Input,
    ) -> Result<WatchOutcome<Schema, Intent>, Denial>
    where
        I: ApplicationManagedIndexBinding<Schema>,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + 'static,
    {
        let governance = QueryGovernance::Capability {
            capability,
            operation,
            input,
        };
        let mut completed = None;
        let advancement = self
            .application
            .with_application_advancement(self.scope, |phase| {
                completed = Some(self.poll_watch_governed(&phase, watch, governance));
            })
            .map_err(Denial::ExecutionRequest);
        revocation::cancel_if_revoked(watch, finish_next(advancement, completed))
    }

    /// Poll under fresh governance within a caller-funded phase.
    pub fn next_watch_governed_in_advancement<I, Capability, Operation, Input>(
        self,
        phase: &AdvancementPhase<'_>,
        watch: &mut WorthQueryManagedIndexWatch<Schema, I>,
        access: &WorthQueryGovernedReadAccess<Schema, Capability, Operation, Input>,
        approved: Option<&WorthQueryApprovedElevation>,
    ) -> Result<WatchOutcome<Schema, Intent>, Denial>
    where
        I: ApplicationManagedIndexBinding<Schema>,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + Clone
            + 'static,
    {
        let result = self.poll_watch_governed(phase, watch, governance(access, approved));
        revocation::cancel_if_revoked(watch, result)
    }

    fn poll_watch_governed<I, Capability, Operation, Input>(
        self,
        phase: &AdvancementPhase<'_>,
        watch: &mut WorthQueryManagedIndexWatch<Schema, I>,
        governance: QueryGovernance<'_, Schema, Capability, Operation, Input>,
    ) -> Result<WatchOutcome<Schema, Intent>, Denial>
    where
        I: ApplicationManagedIndexBinding<Schema>,
        Operation: ApplicationOperationMarkerIdentity<Schema> + 'static,
        Operation::InputBinding: ApplicationStructuredValueBinding<Value = Input>,
        Input: ApplicationCapabilityRequest<Schema, Capability, Scope = Scope<Schema, Intent>>
            + 'static,
    {
        if self.retained.is_some() {
            return Err(Denial::RequestMode);
        }
        self.with_admitted_governed_query(
            phase,
            governance,
            |application, binding, external, plan| {
                application
                    .next_application_managed_index_watch::<Intent::Binding, I>(
                        phase, binding, external, plan, watch,
                    )
                    .map_err(Denial::ManagedIndex)
            },
        )
    }
}

fn governance<'approval, S, C, O, Input: Clone>(
    access: &WorthQueryGovernedReadAccess<S, C, O, Input>,
    approved: Option<&'approval WorthQueryApprovedElevation>,
) -> QueryGovernance<'approval, S, C, O, Input> {
    let capability = access.capability();
    let operation = access.operation();
    let input = access.input();
    match approved {
        Some(approved) => QueryGovernance::ApprovedElevation {
            approved,
            capability,
            operation,
            input,
        },
        None => QueryGovernance::Capability {
            capability,
            operation,
            input,
        },
    }
}
