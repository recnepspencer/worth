//! Input data and original read custody live through the actual handler plan.
use super::{DecisionContextUse, DecisionReader, InstalledMutationHandlerRegistry};
use crate::domain_computation::primary_graph::{
    application_contribution::QueryMemoryReservation, WorthQueryCompleteApplicationReadSet,
    WorthQueryProjectedApplicationMutation,
};
use worth_query_declaration::facade::application_operation::{
    ApplicationMutationBinding, ApplicationMutationScopeBinding,
};
use worth_query_execution_lineage::facade::primary_graph::handler::WorthQueryDecisionPlan;
use worth_query_installation::facade::ApplicationSchema;

pub(crate) type Reads<S, B> =
    WorthQueryCompleteApplicationReadSet<
        S,
        <B as ApplicationMutationBinding<S>>::Operation,
        <B as ApplicationMutationBinding<S>>::Input,
        <<B as ApplicationMutationBinding<S>>::ScopeBinding as ApplicationMutationScopeBinding<
            S,
        >>::Scope,
        WorthQueryProjectedApplicationMutation,
    >;

pub(crate) trait CapturedMutationInput<S, B>
where
    S: ApplicationSchema,
    B: ApplicationMutationBinding<S>,
{
    fn prepare(
        self: Box<Self>,
        handlers: &InstalledMutationHandlerRegistry<S>,
        input: &B::Input,
        reader: DecisionReader<'_, '_, '_, S, B>,
    ) -> WorthQueryDecisionPlan<B::Decision, B::Denial>;
}

pub(crate) struct PreparedMutationInputs<S, B>
where
    S: ApplicationSchema,
    B: ApplicationMutationBinding<S>,
{
    value: Box<dyn CapturedMutationInput<S, B>>,
    retained: CapturedInputRetention<S, B>,
    context_use: DecisionContextUse,
}

pub(crate) struct CapturedInputRetention<S, B>
where
    S: ApplicationSchema,
    B: ApplicationMutationBinding<S>,
{
    reads: Reads<S, B>,
    memory: Option<QueryMemoryReservation>,
}

impl<S: ApplicationSchema, B: ApplicationMutationBinding<S>> PreparedMutationInputs<S, B> {
    pub(crate) fn new(
        value: Box<dyn CapturedMutationInput<S, B>>,
        reads: Reads<S, B>,
        memory: Option<QueryMemoryReservation>,
        context_use: DecisionContextUse,
    ) -> Self {
        Self {
            value,
            retained: CapturedInputRetention { reads, memory },
            context_use,
        }
    }

    pub(crate) fn context_use(&self) -> DecisionContextUse {
        self.context_use
    }

    pub(crate) fn prepare(
        self,
        handlers: &InstalledMutationHandlerRegistry<S>,
        input: &B::Input,
        reader: DecisionReader<'_, '_, '_, S, B>,
    ) -> (
        WorthQueryDecisionPlan<B::Decision, B::Denial>,
        CapturedInputRetention<S, B>,
    ) {
        (self.value.prepare(handlers, input, reader), self.retained)
    }
}

impl<S: ApplicationSchema, B: ApplicationMutationBinding<S>> CapturedInputRetention<S, B> {
    pub(crate) fn into_parts(self) -> (Reads<S, B>, Option<QueryMemoryReservation>) {
        (self.reads, self.memory)
    }
}
