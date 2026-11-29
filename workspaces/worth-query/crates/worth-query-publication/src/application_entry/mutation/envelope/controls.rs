//! Per-stage mutation admission and synchronous producer bounds.
use super::*;
use worth_query_declaration::facade::application_operation::ApplicationMutationScopeBinding;
use worth_query_declaration::facade::application_schema::TypedMutationPreconditions;

type Preconditions<S, I> = TypedMutationPreconditions<
    S,
    <<I as ApplicationMutationIntent<S>>::Binding as ApplicationMutationBinding<S>>::Operation,
    <<<I as ApplicationMutationIntent<S>>::Binding as ApplicationMutationBinding<S>>::ScopeBinding as ApplicationMutationScopeBinding<S>>::Scope,
>;

pub struct WorthQueryEditStageControls<S: ApplicationSchema, I: ApplicationMutationIntent<S>> {
    pub(super) preconditions: Preconditions<S, I>,
    pub(super) producer_round_limits: super::super::ApplicationProducerRoundLimits,
}

impl<S: ApplicationSchema, I: ApplicationMutationIntent<S>> Default
    for WorthQueryEditStageControls<S, I>
{
    fn default() -> Self {
        Self {
            preconditions: Default::default(),
            producer_round_limits: Default::default(),
        }
    }
}

impl<S: ApplicationSchema, I: ApplicationMutationIntent<S>> WorthQueryEditStageControls<S, I> {
    pub fn preconditions(mut self, preconditions: Preconditions<S, I>) -> Self {
        self.preconditions = preconditions;
        self
    }

    pub fn producer_round_limits(
        mut self,
        limits: super::super::ApplicationProducerRoundLimits,
    ) -> Self {
        self.producer_round_limits = limits;
        self
    }
}
